set -euo pipefail

check_app() {
  local app="$1" expected="$2"
  codesign --verify --strict --verbose "$app"
  lipo "$app/Contents/MacOS/vagflash-app" -verify_arch arm64
  lipo "$app/Contents/MacOS/vagflash-app" -verify_arch x86_64
  test "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" = "$expected"
}

mount=$(mktemp -d)
app="$(mktemp -d)/VAG Flash.app"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$RUNNER_TEMP/previous/VAG-Flash.dmg"
trap 'hdiutil detach "$mount"' EXIT
check_app "$mount/VAG Flash.app" "$VAGFLASH_FROM"
ditto --noextattr "$mount/VAG Flash.app" "$app"
export VAGFLASH_TEST_EXE="$app/Contents/MacOS/vagflash-app"
node .github/test-update.mjs
check_app "$app" "$VAGFLASH_TO"
if [[ "${RUNNER_ENVIRONMENT:-}" == github-hosted ]]; then
  "$VAGFLASH_TEST_EXE" &
  pid=$!
  sleep 8
  kill -0 "$pid"
  kill "$pid"
fi
