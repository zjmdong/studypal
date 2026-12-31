#!/usr/bin/env bash
# Builds the native macOS app. Everything it generates goes to one cache folder.
#   build.sh [debug|release]   build the app and print its path
#   build.sh package <folder> [official]  release build in that folder, as a checked disk image and as
#                              an update; "official" gives it the identity of the released app
#   build.sh test              the backend tests, then the Swift tests
#   build.sh cargo …           any cargo command with the settings of this build
#   build.sh clean             delete the cache folder
# Xcode calls "backend" and "resources" itself while it builds the project.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
export STUDYPAL_BUILD_CACHE=${STUDYPAL_BUILD_CACHE:-$HOME/Library/Caches/StudyPal-build}
native=$root/local-data/native-build
models=$root/local-data/models
opencv=$native/opencv-static
sherpa=$native/sherpa-onnx-v2.0.3-osx-arm64-shared-lib/lib
kws=sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20

rust() {
  # Rust from rustup's installer, from Homebrew, or wherever the caller has it.
  local found
  found=$(command -v cargo || true)
  export PATH=$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/opt/rustup/bin${found:+:${found%/*}}
  export MACOSX_DEPLOYMENT_TARGET=13.0 CARGO_TARGET_DIR=$STUDYPAL_BUILD_CACHE/cargo CARGO_INCREMENTAL=0
  export CARGO_PROFILE_DEV_DEBUG=line-tables-only
  export SHERPA_ONNX_LIB_DIR=$sherpa OPENCV_INCLUDE_PATHS=$opencv/include/opencv4
  export OPENCV_LINK_PATHS=$opencv/lib,$opencv/lib/opencv4/3rdparty
  export OPENCV_LINK_LIBS=static=opencv_videoio,static=opencv_imgcodecs,static=opencv_imgproc,static=opencv_core,static=liblibjpeg-turbo,static=tegra_hal,static=zlib
  export DYLD_LIBRARY_PATH=$sherpa ORT_DYLIB_PATH=$sherpa/libonnxruntime.dylib
  LIBCLANG_PATH=$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib
  export LIBCLANG_PATH
  # Xcode's own variables confuse the build scripts of some crates.
  unset SDKROOT LIBRARY_PATH CPATH || true
  cargo "$1" --manifest-path "$root/Cargo.toml" "${@:2}"
}

check_native() {
  [[ -e $opencv/lib/libopencv_core.a && -e $sherpa/libonnxruntime.dylib && -e $models/studypal_page_v1.onnx ]] || {
    echo 'error: native libraries or models are missing. Run: bash setup.sh' >&2
    exit 1
  }
}

case "${1:-debug}" in
backend)
  check_native
  lib=$STUDYPAL_BUILD_CACHE/cargo/$([[ $CONFIGURATION == Release ]] && echo release || echo debug)/libstudypal_core.a
  [[ $PRODUCT_BUNDLE_IDENTIFIER == com.studypal.tutor ]] || export STUDYPAL_KEYCHAIN='StudyPal Development'
  rust build --locked $([[ $CONFIGURATION != Release ]] || echo --release)
  # The linker does not notice a new library by itself.
  program=$TARGET_BUILD_DIR/$EXECUTABLE_PATH
  for built in "$program" "$program.debug.dylib"; do
    if [[ -e $built && $lib -nt $built ]]; then rm -f "$built"; fi
  done
  ;;
resources)
  contents=$TARGET_BUILD_DIR/$CONTENTS_FOLDER_PATH
  mkdir -p "$contents/Frameworks" "$contents/Resources/models/$kws" "$contents/Resources/web/fonts" "$contents/Resources/brand/examples"
  for lib in "$sherpa/"{libonnxruntime,libsherpa-onnx-c-api}.dylib; do
    copy=$contents/Frameworks/$(basename "$lib")
    if [[ ! $copy -nt $lib || ! $copy -nt $here/build.sh ]]; then
      cp -LX "$lib" "$copy"
      # Names that only a debugger needs.
      strip -x "$copy" 2>/dev/null
      codesign --force --sign "${EXPANDED_CODE_SIGN_IDENTITY:--}" "$copy"
    fi
  done
  # The weights take half the space on disk; see the script.
  shipped=$contents/Resources/models
  for model in {studypal_page_v1,pp_lcnet_x1_0_doc_ori,{palm_detection,handpose_estimation}_mediapipe_2023feb}.onnx \
    $kws/{encoder,decoder,joiner}-epoch-13-avg-2-chunk-8-left-64.onnx; do
    if [[ ! $shipped/$model -nt $models/$model || ! $shipped/$model -nt $root/scripts/shrink-models.py || ! $shipped/$model -nt $here/build.sh ]]; then
      rm -f "$shipped/$model"
      python3 "$root/scripts/shrink-models.py" "$models/$model" "$shipped/$model"
    fi
  done
  cp -X "$models/$kws/"{tokens.txt,en.phone} "$shipped/$kws/"
  cp -X "$here/richtext/"rich.{html,js} "$here/richtext/dist/"reader.{js,css} "$contents/Resources/web/"
  cp -X "$here/richtext/dist/fonts/"* "$contents/Resources/web/fonts/"
  cp -X "$root/assets/"{mark.svg,logo-primary.svg,logo-reverse.svg,ink-loop.webp,BricolageGrotesque.woff2} "$contents/Resources/brand/"
  cp -X "$root/assets/examples/"*.png "$contents/Resources/brand/examples/"
  rm -rf "$contents/Resources/licenses"
  cp -RX "$root/licenses" "$contents/Resources/"
  cp -X "$here/richtext/dist/LICENSES.txt" "$contents/Resources/licenses/web-libraries.txt"
  icons=$DERIVED_FILE_DIR/AppIcon.iconset
  rm -rf "$icons" && mkdir -p "$icons" && cp -X "$root/icons/macos/"*.png "$icons/"
  iconutil -c icns -o "$contents/Resources/AppIcon.icns" "$icons"
  chmod -R u=rwX,go=rX "$contents/Resources"
  xattr -cr "$contents"
  ;;
debug | release)
  configuration=$([[ ${1:-debug} == release ]] && echo Release || echo Debug)
  xcodebuild -project "$here/StudyPal.xcodeproj" -scheme StudyPal -configuration "$configuration" \
    -derivedDataPath "$STUDYPAL_BUILD_CACHE/xcode" -destination 'platform=macOS,arch=arm64' -quiet build "${@:2}"
  echo "$STUDYPAL_BUILD_CACHE/xcode/Build/Products/$configuration/StudyPal.app"
  ;;
package)
  out=$(mkdir -p "${2:?folder for the disk image}" && cd "$2" && pwd)
  # A fresh copy: Xcode does not sign again when only a library or a model has changed.
  rm -rf "$STUDYPAL_BUILD_CACHE/xcode/Build/Products/Release/StudyPal.app"
  app=$("$0" release ${3:+PRODUCT_BUNDLE_IDENTIFIER=com.studypal.tutor} | tail -1)
  version=$(defaults read "$app/Contents/Info" CFBundleShortVersionString)
  dmg=$out/StudyPal_${version}_aarch64.dmg
  COPYFILE_DISABLE=1 tar -czf "$out/StudyPal_${version}_aarch64.app.tar.gz" -C "$(dirname "$app")" StudyPal.app
  work=$(mktemp -d)
  trap 'hdiutil detach "$work/mnt" -quiet 2>/dev/null || true; rm -rf "$work"' EXIT
  mkdir "$work/disk" "$work/mnt"
  ditto "$app" "$work/disk/StudyPal.app"
  ln -s /Applications "$work/disk/Applications"
  mkdir "$work/disk/.background" && cp -X "$root/icons/dmg/background.png" "$work/disk/.background/"
  hdiutil create -volname StudyPal -srcfolder "$work/disk" -fs HFS+ -format UDRW -ov "$work/rw.dmg" -quiet
  # The picture behind the icons is found through the usual place of the disk, so it must be mounted there.
  disk=$(hdiutil attach "$work/rw.dmg" -readwrite -noverify -noautoopen -nobrowse 2>/dev/null | sed -n 's|.*\(/Volumes/.*\)|\1|p')
  python3 "$root/scripts/macos-dmg-layout.py" "$disk"
  sync
  hdiutil detach "$disk" -quiet || { sleep 3; hdiutil detach "$disk" -force -quiet; }
  hdiutil convert "$work/rw.dmg" -format ULMO -ov -o "$dmg" -quiet
  bash "$root/scripts/macos-dmg-volume-icon.sh" "$dmg" "$root/icons/dmg/volume.icns" ULMO
  (cd "$root" && bash scripts/check-macos-bundle.sh "$dmg" "$version")
  (cd "$out" && shasum -a 256 "$(basename "$dmg")" >"$dmg.sha256")
  echo "$dmg"
  ;;
test)
  check_native
  rust test --locked -p studypal -p studypal-updater
  xcodebuild -project "$here/StudyPal.xcodeproj" -scheme StudyPal -configuration Debug \
    -derivedDataPath "$STUDYPAL_BUILD_CACHE/xcode" -destination 'platform=macOS,arch=arm64' -quiet test
  ;;
cargo) rust "${@:2}" ;;
clean) rm -rf "$STUDYPAL_BUILD_CACHE" ;;
*)
  sed -n '2,10p' "$0"
  exit 2
  ;;
esac
