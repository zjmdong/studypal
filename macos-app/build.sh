#!/usr/bin/env bash
# Builds the native macOS app. Everything it generates goes to one cache folder.
#   build.sh [debug|release]   build the app and print its path
#   build.sh package <folder>  release build as a checked disk image in that folder
#   build.sh test              backend tests for the native host, then the Swift tests
#   build.sh cargo …           any cargo command with the settings of this build
#   build.sh clean             delete the cache folder
# Xcode calls "backend" and "resources" itself while it builds the project.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
export STUDYPAL_BUILD_CACHE=${STUDYPAL_BUILD_CACHE:-$HOME/Library/Caches/StudyPal-build}
native=$root/local-data/native-build
models=$root/local-data/models
opencv=$native/opencv-arm64-static
sherpa=$native/sherpa-onnx-v2.0.3-osx-arm64-shared-lib/lib
kws=sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20

rust() {
  export PATH=$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin
  export MACOSX_DEPLOYMENT_TARGET=13.0 CARGO_TARGET_DIR=$STUDYPAL_BUILD_CACHE/cargo CARGO_INCREMENTAL=0
  export CARGO_PROFILE_DEV_DEBUG=line-tables-only
  export SHERPA_ONNX_LIB_DIR=$sherpa OPENCV_LINK_LIBS=opencv_world
  export OPENCV_INCLUDE_PATHS=$native/opencv-arm64/include/opencv4 OPENCV_LINK_PATHS=$native/opencv-arm64/lib
  export DYLD_LIBRARY_PATH=$native/opencv-arm64/lib:$sherpa ORT_DYLIB_PATH=$sherpa/libonnxruntime.dylib
  LIBCLANG_PATH=$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib
  export LIBCLANG_PATH
  # Xcode's own variables confuse the build scripts of some crates.
  unset SDKROOT LIBRARY_PATH CPATH || true
  cargo "$1" --manifest-path "$root/Cargo.toml" "${@:2}"
}

check_native() {
  [[ -e $sherpa/libonnxruntime.dylib && -e $models/studypal_page_v1.onnx ]] || {
    echo 'error: native libraries or models are missing. Run: bash setup.sh' >&2
    exit 1
  }
}

# OpenCV as static libraries, so that the app only carries the functions it calls.
static_opencv() {
  [[ ! -e $opencv/lib/libopencv_core.a ]] || return 0
  local source=$native/opencv-4.12.0 build=$STUDYPAL_BUILD_CACHE/opencv
  export PATH=$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH
  [[ -d $source/.git ]] || git clone --depth 1 --branch 4.12.0 https://github.com/opencv/opencv.git "$source"
  [[ $(git -C "$source" rev-parse HEAD) == 49486f61fb25722cbcf586b7f4320921d46fb38e ]]
  env -u SDKROOT cmake -S "$source" -B "$build" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$opencv" -DBUILD_SHARED_LIBS=OFF \
    -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=13.0 \
    -DBUILD_LIST=core,imgproc,imgcodecs,videoio -DWITH_ADE=OFF \
    -DBUILD_EXAMPLES=OFF -DBUILD_TESTS=OFF -DBUILD_PERF_TESTS=OFF -DBUILD_opencv_apps=OFF \
    -DBUILD_JAVA=OFF -DBUILD_opencv_python3=OFF -DWITH_AVFOUNDATION=ON -DWITH_FFMPEG=OFF \
    -DWITH_GSTREAMER=OFF -DWITH_OPENCL=OFF -DWITH_OPENEXR=OFF -DWITH_TIFF=OFF -DWITH_WEBP=OFF \
    -DWITH_JASPER=OFF -DWITH_AVIF=OFF -DWITH_PNG=OFF -DWITH_OPENJPEG=OFF -DWITH_IPP=OFF \
    -DWITH_ITT=OFF -DWITH_LAPACK=OFF -DBUILD_JPEG=ON -DBUILD_ZLIB=ON -DWITH_PROTOBUF=OFF
  env -u SDKROOT cmake --build "$build" --target install
  rm -rf "$build"
}

case "${1:-debug}" in
backend)
  check_native
  static_opencv
  lib=$STUDYPAL_BUILD_CACHE/cargo/$([[ $CONFIGURATION == Release ]] && echo native || echo debug)/libstudypal_mac.a
  [[ $PRODUCT_BUNDLE_IDENTIFIER == com.studypal.tutor ]] || export STUDYPAL_KEYCHAIN='StudyPal Development'
  if [[ $CONFIGURATION == Release ]]; then rust build --locked -p studypal-mac --profile native; else rust build --locked -p studypal-mac; fi
  # The linker does not notice a new library by itself.
  program=$TARGET_BUILD_DIR/$EXECUTABLE_PATH
  for built in "$program" "$program.debug.dylib"; do
    if [[ -e $built && $lib -nt $built ]]; then rm -f "$built"; fi
  done
  ;;
resources)
  contents=$TARGET_BUILD_DIR/$CONTENTS_FOLDER_PATH
  mkdir -p "$contents/Frameworks" "$contents/Resources/models/$kws" "$contents/Resources/web/fonts" "$contents/Resources/brand/examples"
  rm -f "$contents/Frameworks/"libopencv*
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
  cp -X "$root/frontend/vendor/reader."{js,css} "$here/web/"* "$contents/Resources/web/"
  cp -X "$root/frontend/vendor/fonts/"* "$contents/Resources/web/fonts/"
  cp -X "$root/frontend/assets/"{mark.svg,logo-primary.svg,logo-reverse.svg,ink-loop.webp} "$contents/Resources/brand/"
  cp -X "$root/frontend/fonts/BricolageGrotesque.woff2" "$contents/Resources/brand/"
  cp -X "$root/frontend/assets/examples/"*.png "$contents/Resources/brand/examples/"
  rm -rf "$contents/Resources/licenses"
  cp -RX "$root/licenses" "$contents/Resources/"
  cp -X "$root/frontend/fonts/OFL-BricolageGrotesque.txt" "$contents/Resources/licenses/"
  for language in en zh-Hans; do
    mkdir -p "$contents/Resources/$language.lproj"
    cp -X "$root/macos/$language.lproj/InfoPlist.strings" "$contents/Resources/$language.lproj/"
  done
  icons=$DERIVED_FILE_DIR/AppIcon.iconset
  rm -rf "$icons" && mkdir -p "$icons" && cp -X "$root/icons/macos/"*.png "$icons/"
  iconutil -c icns -o "$contents/Resources/AppIcon.icns" "$icons"
  chmod -R u=rwX,go=rX "$contents/Resources"
  xattr -cr "$contents"
  ;;
debug | release)
  configuration=$([[ ${1:-debug} == release ]] && echo Release || echo Debug)
  xcodebuild -project "$here/StudyPal.xcodeproj" -scheme StudyPal -configuration "$configuration" \
    -derivedDataPath "$STUDYPAL_BUILD_CACHE/xcode" -destination 'platform=macOS,arch=arm64' -quiet build
  echo "$STUDYPAL_BUILD_CACHE/xcode/Build/Products/$configuration/StudyPal.app"
  ;;
package)
  out=$(mkdir -p "${2:?folder for the disk image}" && cd "$2" && pwd)
  # A fresh copy: Xcode does not sign again when only a library or a model has changed.
  rm -rf "$STUDYPAL_BUILD_CACHE/xcode/Build/Products/Release/StudyPal.app"
  app=$("$0" release | tail -1)
  version=$(defaults read "$app/Contents/Info" CFBundleShortVersionString)
  dmg=$out/StudyPal_${version}_aarch64.dmg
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
  rust test --locked -p studypal-mac
  xcodebuild -project "$here/StudyPal.xcodeproj" -scheme StudyPal -configuration Debug \
    -derivedDataPath "$STUDYPAL_BUILD_CACHE/xcode" -destination 'platform=macOS,arch=arm64' -quiet test
  ;;
cargo) rust "${@:2}" ;;
clean) rm -rf "$STUDYPAL_BUILD_CACHE" ;;
*)
  sed -n '2,9p' "$0"
  exit 2
  ;;
esac
