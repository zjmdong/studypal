#!/usr/bin/env bash
set -euo pipefail
# Use the current user's macOS temp directory, separate from all installed apps.
temp=$(mktemp -d "${TMPDIR:-/tmp}/studypal-updater.XXXXXXXX")
temp=$(cd "$temp" && pwd -P)
trap 'rm -rf -- "$temp"' EXIT
umask 077
pnpm dlx @tauri-apps/cli@2.13.0 signer generate --ci --password "" --write-keys "$temp/disposable.key" > /dev/null
export FIXTURE_PUBLIC_KEY="$(cat "$temp/disposable.key.pub")"
export TAURI_SIGNING_PRIVATE_KEY="$temp/disposable.key" TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
for v in 0.1.11-test 0.1.12-test; do
  FIXTURE_VERSION=$v bash setup.sh --fixture-app
  app=target/debug/bundle/macos/StudyPal.app
  test "$("$app/Contents/MacOS/studypal" --version)" = "StudyPal $v"
  if [[ $v == 0.1.11-test ]]; then
    ditto "$app" "$temp/StudyPal.app"
  else
    target="$temp/StudyPal_${v}_aarch64.app.tar.gz"
    cp "$app.tar.gz" "$target"
    cp "$app.tar.gz.sig" "$target.sig"
  fi
done
unset TAURI_SIGNING_PRIVATE_KEY TAURI_SIGNING_PRIVATE_KEY_PASSWORD FIXTURE_PUBLIC_KEY
node tests/macos-update.mjs "$temp"
