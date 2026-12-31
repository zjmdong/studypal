#!/usr/bin/env bash
# Updates copies of the debug app in a temporary folder with a throwaway key and a local
# release server: damaged and cut downloads, a package that is no app, cancelling, skipping,
# then a real update that has to keep the data. Never touches an installed StudyPal.
#   update-test.sh <folder for the pictures>
set -euo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
built=${STUDYPAL_BUILD_CACHE:-$HOME/Library/Caches/StudyPal-build}/xcode/Build/Products/Debug/StudyPal.app
cli() { pnpm dlx @tauri-apps/cli@2.13.0 "$@"; }
temp=$(cd "$(mktemp -d)" && pwd -P)
suite=com.studypal.updatetest.$$
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$temp"; defaults delete $suite >/dev/null 2>&1 || true; rm -rf ~/Library/{WebKit,Caches,HTTPStorages}/com.studypal.updatetest ~/Library/Preferences/com.studypal.updatetest*.plist' EXIT
key=$temp/key
cli signer generate --ci --password "" --write-keys "$key" >/dev/null 2>&1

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

copy 0.1.12-test "$temp"
expect "$(version)" 'StudyPal 0.1.12-test' 'the app before the update'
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
expect "$(version)" 'StudyPal 0.1.13-test' 'the app after the update'
codesign --verify --deep --strict "$temp/StudyPal.app"
"$temp/StudyPal.app/Contents/MacOS/studypal" --sensors --self-check
expect "$(ls "$temp" | tr '\n' ' ')" "$(ls "$temp" | grep -v 'tauri_' | tr '\n' ' ')" 'nothing is left behind'
grep -q 'TOUR DONE' "$log"
