#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
root=$PWD
[[ $(uname -sm) == 'Darwin arm64' ]] || { echo 'An Apple Silicon macOS host is required' >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=13.0
cache=$root/local-data/native-build
sdk=$cache/opencv-arm64
models=$root/local-data/models
mkdir -p "$cache" "$models"
mode=${1:---debug}
case "$mode" in --debug|--release|--package|--opencv-only|--test|--fixture-app) ;; *) exit 2 ;; esac

fetch() {
  local url=$1 dest=$2 hash=$3
  if [[ -f $dest ]] && echo "$hash  $dest" | shasum -a 256 --status -c; then return; fi
  curl --fail --location --retry 3 --output "$dest.part" "$url"
  echo "$hash  $dest.part" | shasum -a 256 -c
  mv "$dest.part" "$dest"
}

if [[ ! -e $sdk/lib/libopencv_world.dylib ]]; then
  source_dir=$cache/opencv-4.12.0
  if [[ ! -d $source_dir/.git ]]; then git clone --depth 1 --branch 4.12.0 https://github.com/opencv/opencv.git "$source_dir"; fi
  [[ $(git -C "$source_dir" rev-parse HEAD) == 49486f61fb25722cbcf586b7f4320921d46fb38e ]]
  cmake -S "$source_dir" -B "$cache/build-opencv-arm64" -G Ninja \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$sdk" -DCMAKE_INSTALL_NAME_DIR=@rpath \
    -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=13.0 \
    -DBUILD_LIST=core,imgproc,imgcodecs,videoio,highgui,world -DBUILD_opencv_world=ON \
    -DBUILD_SHARED_LIBS=ON -DBUILD_EXAMPLES=OFF -DBUILD_TESTS=OFF -DBUILD_PERF_TESTS=OFF \
    -DBUILD_opencv_apps=OFF -DBUILD_JAVA=OFF -DBUILD_opencv_python3=OFF \
    -DWITH_AVFOUNDATION=ON -DWITH_FFMPEG=OFF -DWITH_GSTREAMER=OFF -DWITH_OPENCL=OFF \
    -DWITH_OPENEXR=OFF -DWITH_TIFF=OFF -DWITH_WEBP=OFF -DWITH_JASPER=OFF -DWITH_AVIF=OFF \
    -DWITH_PNG=OFF -DWITH_OPENJPEG=OFF -DWITH_IPP=OFF -DWITH_ITT=OFF -DWITH_LAPACK=OFF \
    -DBUILD_JPEG=ON -DBUILD_ZLIB=ON -DWITH_PROTOBUF=OFF
  cmake --build "$cache/build-opencv-arm64" --target install --parallel "$(sysctl -n hw.ncpu)"
fi
[[ $mode != --opencv-only ]] || exit 0
zoo=https://media.githubusercontent.com/media/opencv/opencv_zoo/48b10fa505aeb51fbd127fc60a5c660040e823b7/models
fetch "$zoo/palm_detection_mediapipe/palm_detection_mediapipe_2023feb.onnx" "$models/palm_detection_mediapipe_2023feb.onnx" 78ff51c38496b7fc8b8ebdb6cc8c1abb02fa6c38427c6848254cdaba57fcce7c
fetch "$zoo/handpose_estimation_mediapipe/handpose_estimation_mediapipe_2023feb.onnx" "$models/handpose_estimation_mediapipe_2023feb.onnx" db0898ae717b76b075d9bf563af315b29562e11f8df5027a1ef07b02bef6d81c
rm -f "$models/yolo_doc_v1.onnx"
cp models/studypal_page_v1.onnx "$models/"
fetch https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/resolve/7330ab7039123e46af2dc03154b9969aa412c61d/inference.onnx "$models/pp_lcnet_x1_0_doc_ori.onnx" af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92
kws=sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20
fetch "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/$kws.tar.bz2" "$models/$kws.tar.bz2" 68447f4fbc67e70eee3a93961f36e81e98f47aef73ce7e7ca00885c6cd3616a6
tar -xjf "$models/$kws.tar.bz2" -C "$models" "$kws/en.phone" "$kws/tokens.txt" "$kws/"{encoder,decoder,joiner}-epoch-13-avg-2-chunk-8-left-64.onnx
sherpa=sherpa-onnx-v2.0.3-osx-arm64-shared-lib
fetch "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/$sherpa.tar.bz2" "$cache/$sherpa.tar.bz2" 632ea83f617d9995f01a889cc61f19579e64b0964f67e84a3526a94a049d0c70
tar -xjf "$cache/$sherpa.tar.bz2" -C "$cache"
export SHERPA_ONNX_LIB_DIR="$cache/$sherpa/lib" OPENCV_INCLUDE_PATHS="$sdk/include/opencv4"
export OPENCV_LINK_PATHS="$sdk/lib" OPENCV_LINK_LIBS=opencv_world
export DYLD_LIBRARY_PATH="$sdk/lib:$SHERPA_ONNX_LIB_DIR" ORT_DYLIB_PATH="$SHERPA_ONNX_LIB_DIR/libonnxruntime.dylib"
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
case "$mode" in
 --test) cargo fmt --check; cargo clippy --locked -- -D warnings; cargo test --locked; exit ;;
 --debug) cargo build --locked; ;;
 --release) cargo build --release --locked; ;;
esac
# Stage pinned libraries outside target/Frameworks because tauri-build clears target/Frameworks before copying.
stage=$cache/frameworks
rm -rf "$stage"
mkdir -p "$stage"
world=$(otool -D "$sdk/lib/libopencv_world.dylib" | tail -1 | awk -F/ '{print $NF}')
for lib in "$SHERPA_ONNX_LIB_DIR/"{libonnxruntime,libsherpa-onnx-c-api}.dylib; do cp -L "$lib" "$stage/"; done
cp -L "$sdk/lib/libopencv_world.dylib" "$stage/$world"
if [[ $mode == --debug || $mode == --release ]]; then
  mkdir -p target/Frameworks
  cp "$stage/"*.dylib target/Frameworks/
  if [[ $mode == --release ]]; then
    mkdir -p target/release/models
    cp "$models/"*.onnx target/release/models/
    cp -R "$models/$kws" target/release/models/
  fi
  exit 0
fi
# Tauri copies exactly the selected files and ad-hoc signs the finished bundle.
export KWS="$kws" OPENCV_DYLIB="$world" STUDYPAL_BUILD_MODE="$mode"
config="$cache/macos-bundle.json"
node scripts/macos-config.mjs "$config"
if [[ $mode == --fixture-app ]]; then
  pnpm dlx @tauri-apps/cli@2.13.0 build --debug --config "$config" --bundles app -- --locked
else
  # Tauri skips the Finder layout of the DMG window (background, icon places) on CI.
  # Run it anyway, and fall back to a plain window if Finder cannot be scripted.
  if ! TAURI_BUNDLER_DMG_IGNORE_CI=true pnpm dlx @tauri-apps/cli@2.13.0 build --config "$config" --bundles app,dmg -- --locked; then
    echo "::warning::The DMG window layout failed; building the DMG without it"
    pnpm dlx @tauri-apps/cli@2.13.0 build --config "$config" --bundles app,dmg -- --locked
  fi
  for dmg in target/release/bundle/dmg/*.dmg; do bash scripts/macos-dmg-volume-icon.sh "$dmg" icons/dmg/volume.icns; done
fi
