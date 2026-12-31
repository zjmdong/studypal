#!/usr/bin/env bash
# Downloads and builds what the Mac app needs besides its own code: the models, sherpa-onnx with
# ONNX Runtime, and OpenCV. Run it once, and again after it changes. Then use macos-app/build.sh.
set -euo pipefail
root=$(cd "$(dirname "$0")" && pwd)
[[ $(uname -sm) == 'Darwin arm64' ]] || { echo 'An Apple Silicon Mac is required' >&2; exit 1; }
native=$root/local-data/native-build
models=$root/local-data/models
mkdir -p "$native" "$models"

fetch() { # url, file, SHA-256
  if [[ -f $2 ]] && echo "$3  $2" | shasum -a 256 --status -c; then return; fi
  curl --fail --location --retry 3 --output "$2.part" "$1"
  echo "$3  $2.part" | shasum -a 256 -c
  mv "$2.part" "$2"
}

zoo=https://media.githubusercontent.com/media/opencv/opencv_zoo/48b10fa505aeb51fbd127fc60a5c660040e823b7/models
fetch "$zoo/palm_detection_mediapipe/palm_detection_mediapipe_2023feb.onnx" "$models/palm_detection_mediapipe_2023feb.onnx" 78ff51c38496b7fc8b8ebdb6cc8c1abb02fa6c38427c6848254cdaba57fcce7c
fetch "$zoo/handpose_estimation_mediapipe/handpose_estimation_mediapipe_2023feb.onnx" "$models/handpose_estimation_mediapipe_2023feb.onnx" db0898ae717b76b075d9bf563af315b29562e11f8df5027a1ef07b02bef6d81c
fetch https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/resolve/7330ab7039123e46af2dc03154b9969aa412c61d/inference.onnx "$models/pp_lcnet_x1_0_doc_ori.onnx" af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92
cp "$root/models/studypal_page_v1.onnx" "$models/"
kws=sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20
fetch "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/$kws.tar.bz2" "$models/$kws.tar.bz2" 68447f4fbc67e70eee3a93961f36e81e98f47aef73ce7e7ca00885c6cd3616a6
tar -xjf "$models/$kws.tar.bz2" -C "$models" "$kws/en.phone" "$kws/tokens.txt" "$kws/"{encoder,decoder,joiner}-epoch-13-avg-2-chunk-8-left-64.onnx
sherpa=sherpa-onnx-v2.0.3-osx-arm64-shared-lib
fetch "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/$sherpa.tar.bz2" "$native/$sherpa.tar.bz2" 632ea83f617d9995f01a889cc61f19579e64b0964f67e84a3526a94a049d0c70
tar -xjf "$native/$sherpa.tar.bz2" -C "$native"

# Static libraries, so that the app only carries the functions it calls.
opencv=$native/opencv-static
[[ ! -e $opencv/lib/libopencv_core.a ]] || exit 0
source=$native/opencv-4.12.0
build=$native/build-opencv
[[ -d $source/.git ]] || git clone --depth 1 --branch 4.12.0 https://github.com/opencv/opencv.git "$source"
[[ $(git -C "$source" rev-parse HEAD) == 49486f61fb25722cbcf586b7f4320921d46fb38e ]]
cmake -S "$source" -B "$build" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$opencv" -DBUILD_SHARED_LIBS=OFF \
  -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_OSX_DEPLOYMENT_TARGET=13.0 \
  -DBUILD_LIST=core,imgproc,imgcodecs,videoio -DWITH_ADE=OFF \
  -DBUILD_EXAMPLES=OFF -DBUILD_TESTS=OFF -DBUILD_PERF_TESTS=OFF -DBUILD_opencv_apps=OFF \
  -DBUILD_JAVA=OFF -DBUILD_opencv_python3=OFF -DWITH_AVFOUNDATION=ON -DWITH_FFMPEG=OFF \
  -DWITH_GSTREAMER=OFF -DWITH_OPENCL=OFF -DWITH_OPENEXR=OFF -DWITH_TIFF=OFF -DWITH_WEBP=OFF \
  -DWITH_JASPER=OFF -DWITH_AVIF=OFF -DWITH_PNG=OFF -DWITH_OPENJPEG=OFF -DWITH_IPP=OFF \
  -DWITH_ITT=OFF -DWITH_LAPACK=OFF -DBUILD_JPEG=ON -DBUILD_ZLIB=ON -DWITH_PROTOBUF=OFF
cmake --build "$build" --target install
rm -rf "$build"
