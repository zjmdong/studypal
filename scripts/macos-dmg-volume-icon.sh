#!/usr/bin/env bash
# Gives the mounted DMG its own disk icon. Tauri always uses the app icon for the volume.
set -euo pipefail
dmg=$1
icon=$2
format=${3:-UDZO} # ULMO is smaller
work=$(mktemp -d)
trap 'hdiutil detach "$work/mnt" -quiet 2>/dev/null || true; rm -rf "$work"' EXIT
hdiutil convert "$dmg" -format UDRW -o "$work/rw.dmg" -quiet
mkdir "$work/mnt"
hdiutil attach "$work/rw.dmg" -readwrite -noverify -noautoopen -nobrowse -mountpoint "$work/mnt" -quiet
cp "$icon" "$work/mnt/.VolumeIcon.icns"
SetFile -c icnC "$work/mnt/.VolumeIcon.icns"
SetFile -a C "$work/mnt"
hdiutil detach "$work/mnt" -quiet
hdiutil convert "$work/rw.dmg" -format "$format" $([[ $format != UDZO ]] || echo -imagekey zlib-level=9) -o "$work/out.dmg" -quiet
mv "$work/out.dmg" "$dmg"
