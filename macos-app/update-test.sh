#!/usr/bin/env bash
# Updates copies of the debug app in a temporary folder with a throwaway key and a local
# release server: damaged and cut downloads, a package that is no app, cancelling, skipping,
# then a real update that has to keep the data. Never touches an installed StudyPal.
#   update-test.sh <folder for the pictures> [an earlier Tauri test app]
# With an earlier app (setup.sh --fixture-app, version 0.1.11-test, built with the same key in
# STUDYPAL_UPDATE_KEY), that app is replaced by the native one first.
set -euo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
built=${STUDYPAL_BUILD_CACHE:-$HOME/Library/Caches/StudyPal-build}/xcode/Build/Products/Debug/StudyPal.app
cli() { pnpm dlx @tauri-apps/cli@2.13.0 "$@"; }
temp=$(cd "$(mktemp -d)" && pwd -P)
suite=com.studypal.updatetest.$$
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$temp"; defaults delete $suite >/dev/null 2>&1 || true; rm -rf ~/Library/{WebKit,Caches,HTTPStorages}/com.studypal.updatetest ~/Library/Preferences/com.studypal.updatetest*.plist' EXIT
key=${STUDYPAL_UPDATE_KEY:-$temp/key}
[[ -e $key ]] || cli signer generate --ci --password "" --write-keys "$key" >/dev/null 2>&1

copy() { # version, folder
  mkdir -p "$2"
  ditto "$built" "$2/StudyPal.app"
  plutil -replace CFBundleShortVersionString -string "$1" "$2/StudyPal.app/Contents/Info.plist"
  plutil -replace CFBundleIdentifier -string com.studypal.updatetest "$2/StudyPal.app/Contents/Info.plist"
  codesign --force --sign - --preserve-metadata=entitlements "$2/StudyPal.app" 2>/dev/null
}
sign() { cli signer sign --private-key-path "$key" --password "" --app-version "$1" "$2" >/dev/null 2>&1; }
package() { # version
  copy "$1" "$temp/new-$1"
  mkdir -p "$temp/release-$1"
  COPYFILE_DISABLE=1 tar -czf "$temp/release-$1/StudyPal_$1_aarch64.app.tar.gz" --options gzip:compression-level=1 -C "$temp/new-$1" StudyPal.app
  echo 'no app' >"$temp/release-$1/broken"
  sign "$1" "$temp/release-$1/StudyPal_$1_aarch64.app.tar.gz"
  sign "$1" "$temp/release-$1/broken"
  rm -rf "$temp/new-$1"
}
serve() { # version, port
  python3 "$here/StudyPalTests/releases.py" "$temp/release-$1" "$2" "$1" &
  export STUDYPAL_UPDATE_ENDPOINT=http://127.0.0.1:$2/latest.json,http://127.0.0.1:$2/latest.json
  curl -s --retry 20 --retry-connrefused --retry-delay 0 -o /dev/null "http://127.0.0.1:$2/mode/good"
}
version() { "$temp/StudyPal.app/Contents/MacOS/studypal" --version; }
expect() { [[ $1 == "$2" ]] && echo "ok $3" || { echo "FAILED $3: $1"; exit 1; }; }

if [[ -n ${2:-} ]]; then
  package 0.1.12-test
  ditto "$2" "$temp/StudyPal.app"
  # Never the public identifier: its data may belong to somebody.
  plutil -replace CFBundleIdentifier -string com.studypal.updatetest "$temp/StudyPal.app/Contents/Info.plist"
  codesign --force --deep --sign - "$temp/StudyPal.app" 2>/dev/null
  serve 0.1.12-test 18768
  expect "$(version)" 'StudyPal 0.1.11-test' 'the earlier app'
  curl -s "http://127.0.0.1:18768/mode/damaged" >/dev/null
  said=$("$temp/StudyPal.app/Contents/MacOS/studypal" --test-bundle-update 2>&1 || true)
  [[ $said == *签名* ]] && echo 'ok a damaged package is refused' || { echo "FAILED $said"; exit 1; }
  curl -s "http://127.0.0.1:18768/mode/good" >/dev/null
  STUDYPAL_TEST_DATA_DIR=$(mkdir -p "$temp/old" && echo "$temp/old") "$temp/StudyPal.app/Contents/MacOS/studypal" --test-bundle-update
  rm -rf "$temp/release-0.1.12-test"
  # The earlier app leaves its window to macOS and starts the new program directly. The native
  # app cannot restore that window and still has to open one.
  cat >"$temp/windows.swift" <<'SWIFT'
import AppKit
let app = NSRunningApplication(processIdentifier: Int32(CommandLine.arguments[2])!)!
if CommandLine.arguments[1] == "quit" { app.terminate() } else {
    let all = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as! [[String: Any]]
    print(all.filter { $0["kCGWindowOwnerPID"] as? Int32 == app.processIdentifier && $0["kCGWindowLayer"] as? Int == 0 }.count)
}
SWIFT
  swiftc -o "$temp/windows" "$temp/windows.swift"
  mkdir "$temp/earlier"
  ditto "$2" "$temp/earlier/StudyPal.app"
  plutil -replace CFBundleIdentifier -string com.studypal.updatetest "$temp/earlier/StudyPal.app/Contents/Info.plist"
  codesign --force --deep --sign - "$temp/earlier/StudyPal.app" 2>/dev/null
  STUDYPAL_TEST_DATA_DIR=$temp/old "$temp/earlier/StudyPal.app/Contents/MacOS/studypal" -NSQuitAlwaysKeepsWindows YES >/dev/null 2>&1 & running=$!
  sleep 5; "$temp/windows" quit $running; wait $running || true
  STUDYPAL_TEST_DATA_DIR=$temp/old STUDYPAL_TEST_SUITE=$suite "$temp/StudyPal.app/Contents/MacOS/studypal" >/dev/null 2>&1 & running=$!
  sleep 5
  expect "$("$temp/windows" count $running)" 1 'the native app opens its window after the earlier one'
  "$temp/windows" quit $running; wait $running || true
  defaults delete $suite >/dev/null 2>&1 || true
  rm -rf "$temp/earlier" "$temp/windows" "$temp/windows.swift"
else
  copy 0.1.12-test "$temp"
fi
expect "$(version)" 'StudyPal 0.1.12-test' 'the native app before the update'
codesign --verify --deep --strict "$temp/StudyPal.app"

package 0.1.13-test
serve 0.1.13-test 18769
mkdir "$temp/data"
log=$temp/log
: >"$log"
export STUDYPAL_UPDATE_PUBLIC_KEY=$(cat "$key.pub") STUDYPAL_TEST_DATA_DIR=$temp/data STUDYPAL_TEST_SUITE=$suite
export STUDYPAL_TOUR=$out STUDYPAL_TOUR_PART=update STUDYPAL_TOUR_LOG=$log STUDYPAL_TOUR_SERVICE=http://127.0.0.1:18769
perl -e 'alarm 60; exec @ARGV' "$temp/StudyPal.app/Contents/MacOS/studypal" >/dev/null 2>&1 || true
for _ in {1..40}; do grep -q 'TOUR DONE\|TOUR FAILED' "$log" && break; sleep 0.5; done
cat "$log"
expect "$(version)" 'StudyPal 0.1.13-test' 'the native app after the update'
codesign --verify --deep --strict "$temp/StudyPal.app"
"$temp/StudyPal.app/Contents/MacOS/studypal" --sensors --self-check
expect "$(ls "$temp" | tr '\n' ' ')" "$(ls "$temp" | grep -v 'tauri_\|previous' | tr '\n' ' ')" 'nothing is left behind'
grep -q 'TOUR DONE' "$log"
