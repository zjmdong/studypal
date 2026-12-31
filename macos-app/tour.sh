#!/usr/bin/env bash
# Walks through the debug app on throwaway data and a local stand-in service, and saves
# pictures of its window. Usage: tour.sh <folder for the pictures> [main|live|boards|sidebar]
# STUDYPAL_TOUR_GLASS=0…1 shows the glass as clear or as solid as that system setting would.
# The parts are independent and can run at the same time. The live part needs a recorded
# desk in STUDYPAL_TOUR_VIDEO.
set -euo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
app=${STUDYPAL_BUILD_CACHE:-$HOME/Library/Caches/StudyPal-build}/xcode/Build/Products/Debug/StudyPal.app
part=${2:-main}
case $part in live) port=18766;; boards) port=18767;; sidebar) port=18768;; *) port=18765;; esac
port=${STUDYPAL_TOUR_PORT:-$port}
data=$(mktemp -d)
python3 "$here/StudyPalTests/service.py" $port & service=$!
id=com.studypal.tour.$part.$port
trap 'kill $service 2>/dev/null || true; rm -rf "$data"; defaults delete $id >/dev/null 2>&1 || true; rm -rf ~/Library/Preferences/$id.plist ~/Library/{WebKit,Caches,HTTPStorages}/$id' EXIT
# A copy with a name of its own: size of the window, sidebar and the like stay the person's.
cp -Rc "$app" "$data/StudyPal.app"
app=$data/StudyPal.app
plutil -replace CFBundleIdentifier -string $id "$app/Contents/Info.plist"
codesign --force --sign - --preserve-metadata=entitlements "$app" 2>/dev/null
# Stands in for the microphone while a wake word is trained.
say -v Tingting -o "$data/voice.wav" --data-format=LEI16@16000 "$(printf '小派[[slnc 1400]]%.0s' {1..7})" || rm -f "$data/voice.wav"
if [[ -s $data/voice.wav ]]; then export STUDYPAL_TEST_WAV=$data/voice.wav; fi
if [[ $part == live ]]; then
  say -v Tingting -o "$data/ask.wav" --data-format=LEI16@16000 "[[slnc 2500]]小派[[slnc 300]]这一步为什么要两边同时除以二？"
  say -v Tingting -o "$data/follow.wav" --data-format=LEI16@16000 "我还是不会，你可以写出这一步的结果吗？"
  export STUDYPAL_TEST_WAV=$data/ask.wav STUDYPAL_TEST_FOLLOW_WAV=$data/follow.wav STUDYPAL_TEST_VIDEO=${STUDYPAL_TOUR_VIDEO:?a recorded desk is needed}
fi
STUDYPAL_TOUR_PART=$part STUDYPAL_TEST_DATA_DIR=$data STUDYPAL_TOUR=$out STUDYPAL_TOUR_SERVICE=http://127.0.0.1:$port \
  perl -e 'alarm 120; exec @ARGV' "$app/Contents/MacOS/studypal" ${STUDYPAL_TOUR_GLASS:+-NSGlassTintAmount "$STUDYPAL_TOUR_GLASS"}
