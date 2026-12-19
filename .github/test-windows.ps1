$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Run only on a disposable hosted runner' }

$folder = Join-Path $env:LOCALAPPDATA 'VAG Flash'
$exe = Join-Path $folder 'vagflash-app.exe'
$helper = Join-Path $folder 'vagflash-writer.exe'

function Test-Installation([string]$version) {
    for ($i = 0; $i -lt 90; $i++) {
        if ((Test-Path $exe) -and (Test-Path $helper)) {
            $actual = (Get-Item $exe).VersionInfo.ProductVersion
            if ($actual -eq $version -or $actual -eq "$version.0") { break }
        }
        Start-Sleep -Seconds 1
    }
    if ($i -eq 90) {
        Get-Process -Name '*-installer*', 'vagflash-app' -ErrorAction SilentlyContinue |
            Select-Object ProcessName, MainWindowTitle, Responding | Format-Table
        Get-ChildItem "$env:LOCALAPPDATA/VAG Flash*" -Filter 'vagflash-app.exe' -Recurse |
            Select-Object FullName, @{Name='Version'; Expression={$_.VersionInfo.ProductVersion}} | Format-Table
        throw "Expected $version in $folder, found $actual"
    }

    $app = Start-Process -FilePath $exe -PassThru
    try {
        for ($i = 0; $i -lt 30; $i++) {
            $app.Refresh()
            if ($app.HasExited) { throw "App exited with $($app.ExitCode)" }
            if ($app.MainWindowHandle -ne 0) { break }
            Start-Sleep -Seconds 1
        }
        if ($i -eq 30) { throw 'No application window' }
    } finally {
        if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }
    }

    # An incomplete job must fail before the writer enumerates or opens any drives.
    $name = 'vagflash-writer-' + [Guid]::NewGuid().ToString('N')
    $pipe = [IO.Pipes.NamedPipeServerStream]::new($name, 'InOut', 1, 'Byte', 'Asynchronous')
    try {
        $writer = Start-Process -FilePath $helper -ArgumentList '--pipe', $name -PassThru
        if (!$pipe.WaitForConnectionAsync().Wait(15000)) { throw 'Writer did not connect' }
        $data = [Text.Encoding]::UTF8.GetBytes("{}`n")
        $pipe.Write($data, 0, $data.Length)
        $reply = [IO.StreamReader]::new($pipe).ReadLineAsync()
        if (!$reply.Wait(15000)) { throw 'Writer did not reply' }
        $message = $reply.Result | ConvertFrom-Json
        if ($message.type -ne 'failed' -or $message.code -ne 'writer_protocol') {
            throw 'Unexpected writer response'
        }
        if (!$writer.WaitForExit(15000) -or $writer.ExitCode -ne 0) { throw 'Writer failed' }
    } finally {
        $pipe.Dispose()
    }
    Write-Host "Verified $version window and writer protocol"
}

$installer = Join-Path $env:RUNNER_TEMP 'previous/VAG-Flash-setup.exe'
$setup = Start-Process -FilePath $installer -ArgumentList '/S' -PassThru
if (!$setup.WaitForExit(120000) -or $setup.ExitCode -ne 0) { throw 'NSIS installation failed' }
Test-Installation $env:VAGFLASH_FROM
node .github/test-update.mjs
if ($LASTEXITCODE -ne 0) { throw 'Signed update failed' }
Test-Installation $env:VAGFLASH_TO
