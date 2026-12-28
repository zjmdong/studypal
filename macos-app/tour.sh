#!/usr/bin/env bash
# Walks through the debug app on throwaway data and a local stand-in service, and saves
# pictures of its window. Usage: tour.sh <folder for the pictures>
set -euo pipefail
out=$(mkdir -p "$1" && cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
app=${STUDYPAL_BUILD_CACHE:-$HOME/Library/Caches/StudyPal-build}/xcode/Build/Products/Debug/StudyPal.app
data=$(mktemp -d)
python3 "$here/StudyPalTests/service.py" & service=$!
trap 'kill $service 2>/dev/null || true; rm -rf "$data"' EXIT
# Stands in for the microphone while a wake word is trained.
say -v Tingting -o "$data/voice.wav" --data-format=LEI16@16000 "$(printf '小派[[slnc 1400]]%.0s' {1..7})" || rm -f "$data/voice.wav"
if [[ -s $data/voice.wav ]]; then export STUDYPAL_TEST_WAV=$data/voice.wav; fi
STUDYPAL_TEST_DATA_DIR=$data STUDYPAL_TOUR=$out STUDYPAL_TOUR_SERVICE=http://127.0.0.1:18765 \
  perl -e 'alarm 120; exec @ARGV' "$app/Contents/MacOS/studypal"
