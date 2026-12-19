$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Use a disposable Windows runner' }

function Wait-Endpoint($process, $url) {
    for ($i = 0; $i -lt 45; $i++) {
        if ($process.HasExited) { throw "Process exited with code $($process.ExitCode) before $url was ready" }
        try {
            return Invoke-RestMethod -Uri $url -TimeoutSec 2
        } catch { Start-Sleep -Seconds 1 }
    }
    throw "Timed out waiting for $url"
}

# Elevated WebView2 hosts ignore environment overrides. Set the port through the
# test window only. https://github.com/MicrosoftEdge/WebView2Feedback/issues/5645
$windows = (Get-Content -Raw app/src-tauri/tauri.conf.json | ConvertFrom-Json).app.windows
$main = $windows | Where-Object { $_.label -eq 'main' }
if (!$main) { throw 'Missing main window' }
$main | Add-Member -NotePropertyName additionalBrowserArgs -NotePropertyValue '--remote-debugging-port=9222'
$config = Join-Path $env:RUNNER_TEMP 'accessibility.json'
@{ app = @{ windows = @($windows) } } | ConvertTo-Json -Depth 20 | Set-Content -Encoding utf8 $config
pnpm -C app/ui tauri build --debug --no-bundle --config $config
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo install tauri-driver --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Attach to the app's running WebView2 so the driver matches its runtime, even if Edge differs.
$app = Start-Process -FilePath 'target/debug/vagflash-app.exe' -PassThru -Environment @{
    WEBVIEW2_USER_DATA_FOLDER = (Join-Path $env:RUNNER_TEMP 'accessibility-webview')
}
try {
    $version = Wait-Endpoint $app 'http://127.0.0.1:9222/json/version'
    Write-Host "WebView2 reports $($version.Browser)"
    if ($version.Browser -match 'Edg(?:e|eWebView2|A)?/([0-9.]+)$') {
        $edge = $Matches[1]
    } else {
        $runtime = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' AND ParentProcessId=$($app.Id)" |
            Select-Object -First 1
        if (!$runtime.ExecutablePath) { throw 'WebView2 process not found for VAG Flash' }
        $edge = (Get-Item -LiteralPath $runtime.ExecutablePath).VersionInfo.ProductVersion
    }
    if ($edge -notmatch '^\d+\.\d+\.\d+\.\d+$') { throw "Invalid WebView2 version $edge" }
    Write-Host "Installing EdgeDriver for WebView2 $edge"
    $archive = Join-Path $env:RUNNER_TEMP 'edgedriver.zip'
    Invoke-WebRequest "https://msedgedriver.microsoft.com/$edge/edgedriver_win64.zip" -OutFile $archive
    Expand-Archive $archive -DestinationPath "$env:RUNNER_TEMP/edge"
    $env:PATH = "$env:RUNNER_TEMP/edge;$env:PATH"
    $driver = Start-Process tauri-driver -PassThru
    try {
        Wait-Endpoint $driver 'http://127.0.0.1:4444/status' | Out-Null
        node .github/accessibility.mjs
        if ($LASTEXITCODE -ne 0) { throw 'Desktop accessibility check failed' }
    } finally {
        if (!$driver.HasExited) { Stop-Process -Id $driver.Id }
    }
} finally {
    if (!$app.HasExited) { Stop-Process -Id $app.Id }
}
