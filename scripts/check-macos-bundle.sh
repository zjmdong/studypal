#!/usr/bin/env bash
set -euo pipefail
dmg=$1
version=$2
mount=$(mktemp -d)
trap 'hdiutil detach "$mount" -quiet || true; rmdir "$mount"' EXIT
hdiutil attach "$dmg" -readonly -nobrowse -mountpoint "$mount" -quiet
app="$mount/StudyPal.app"
contents="$app/Contents"
program="$contents/MacOS/studypal"
# The disk has its own icon, and the window shows how to install when Finder could lay it out.
cmp "$mount/.VolumeIcon.icns" icons/dmg/volume.icns
test -L "$mount/Applications"
if [[ -f "$mount/.background/background.png" ]]; then echo "DMG background present"; else echo "::warning::DMG has no background"; fi
codesign --verify --strict --deep --verbose=2 "$app"
codesign -dv --verbose=4 "$app" 2>&1 | grep 'Signature=adhoc'
# Hardened runtime enforces library validation, and ad-hoc signed code has no Team ID,
# so dyld refuses the bundled dylibs on a real Mac. GitHub runners have SIP disabled and
# do not enforce this, so check the signing flags directly.
for f in "$app" "$contents/Frameworks/"*.dylib; do
  flags=$(codesign -dv --verbose=4 "$f" 2>&1 | sed -n 's/^CodeDirectory .*flags=\(0x[0-9a-f]*([^)]*)\).*/\1/p')
  echo "$f: $flags"
  [[ -n $flags && $flags != *runtime* ]] || { echo "Unexpected signing flags on $f" >&2; exit 1; }
done
for key in NSCameraUsageDescription NSMicrophoneUsageDescription; do
  /usr/libexec/PlistBuddy -c "Print :$key" "$contents/Info.plist"
  for locale in en zh-Hans; do plutil -extract "$key" raw "$contents/Resources/$locale.lproj/InfoPlist.strings"; done
done
test "$(/usr/libexec/PlistBuddy -c 'Print :LSMinimumSystemVersion' "$contents/Info.plist")" = '13.0'
for f in "$program" "$contents/Frameworks/"*.dylib; do
  test "$(lipo -archs "$f")" = arm64
  while read -r dep; do
    case "$dep" in
      /usr/lib/*|/System/Library/*) ;;
      @rpath/*) test -f "$contents/Frameworks/${dep#@rpath/}" ;;
      @executable_path/*) test -f "$contents/MacOS/${dep#@executable_path/}" ;;
      *) echo "Unbundled dependency $dep in $f" >&2; exit 1 ;;
    esac
  done < <(otool -L "$f" | tail -n +2 | awk '{print $1}')
  vtool -show-build "$f" | awk '/minos/ {seen++; if ($2+0 > 13) exit 1} END {if (!seen) exit 1}'
done
otool -l "$program" | grep -F '@executable_path/../Frameworks'
models="$contents/Resources/models"
for f in studypal_page_v1 pp_lcnet_x1_0_doc_ori palm_detection_mediapipe_2023feb handpose_estimation_mediapipe_2023feb; do test -s "$models/$f.onnx"; done
for f in en.phone tokens.txt {encoder,decoder,joiner}-epoch-13-avg-2-chunk-8-left-64.onnx; do
  test -s "$models/sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20/$f"
done
unset ORT_DYLIB_PATH DYLD_LIBRARY_PATH
test "$("$program" --version)" = "StudyPal $version"
"$program" --sensors --self-check
