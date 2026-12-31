# Downloads and builds what the Windows app needs besides its own code: the models, sherpa-onnx with
# ONNX Runtime, and OpenCV. Run it once, and again after it changes. Then use windows-app\build.ps1.
$ErrorActionPreference = 'Stop'
$native = Join-Path $PSScriptRoot 'local-data\native-build'
$models = Join-Path $PSScriptRoot 'local-data\models'
New-Item -ItemType Directory -Force $native,$models | Out-Null

function Invoke-Tool([string]$Exe, [string[]]$Arguments) {
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe $($Arguments[0]) failed ($LASTEXITCODE)" }
}
function Get-Package([string]$Url, [string]$File, [string]$Hash) {
    if ((Test-Path -LiteralPath $File) -and (Get-FileHash -LiteralPath $File).Hash -eq $Hash) { return }
    Invoke-Tool curl.exe @('--fail','--location','--retry','3','--output',"$File.part",$Url)
    if ((Get-FileHash -LiteralPath "$File.part").Hash -ne $Hash) { throw "Checksum mismatch for $Url" }
    Move-Item -Force -LiteralPath "$File.part" -Destination $File
}
# The tar of Windows Server hangs on these archives, so 7-Zip goes first where there is one.
function Expand-Package([string]$Archive, [string]$Folder, [string[]]$Members) {
    if (Get-Command 7z.exe -ErrorAction Ignore) {
        $tar = $Archive -replace '\.bz2$'
        Invoke-Tool 7z.exe @('e','-y','-bso0',"-o$(Split-Path $Archive)",$Archive)
        Invoke-Tool 7z.exe (@('x','-y','-bso0',"-o$Folder",$tar) + $Members)
        Remove-Item -LiteralPath $tar
    } else {
        Push-Location -LiteralPath $Folder
        try { Invoke-Tool "$env:SystemRoot\System32\tar.exe" (@('-xf',"./$(Split-Path $Archive -Leaf)") + $Members) } finally { Pop-Location }
    }
}

$zoo = 'https://media.githubusercontent.com/media/opencv/opencv_zoo/48b10fa505aeb51fbd127fc60a5c660040e823b7/models'
Get-Package "$zoo/palm_detection_mediapipe/palm_detection_mediapipe_2023feb.onnx" "$models\palm_detection_mediapipe_2023feb.onnx" '78ff51c38496b7fc8b8ebdb6cc8c1abb02fa6c38427c6848254cdaba57fcce7c'
Get-Package "$zoo/handpose_estimation_mediapipe/handpose_estimation_mediapipe_2023feb.onnx" "$models\handpose_estimation_mediapipe_2023feb.onnx" 'db0898ae717b76b075d9bf563af315b29562e11f8df5027a1ef07b02bef6d81c'
Get-Package 'https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/resolve/7330ab7039123e46af2dc03154b9969aa412c61d/inference.onnx' "$models\pp_lcnet_x1_0_doc_ori.onnx" 'af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92'
Copy-Item -Force -LiteralPath "$PSScriptRoot\models\studypal_page_v1.onnx" -Destination $models
$kws = 'sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20'
Get-Package "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/$kws.tar.bz2" "$models\$kws.tar.bz2" '68447f4fbc67e70eee3a93961f36e81e98f47aef73ce7e7ca00885c6cd3616a6'
Expand-Package "$models\$kws.tar.bz2" $models (@("$kws/en.phone","$kws/tokens.txt") + @('encoder','decoder','joiner' | ForEach-Object { "$kws/$_-epoch-13-avg-2-chunk-8-left-64.onnx" }))
$sherpa = 'sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-lib'
if (!(Test-Path -LiteralPath "$native\$sherpa\lib\sherpa-onnx-c-api.lib")) {
    Get-Package "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/$sherpa.tar.bz2" "$native\$sherpa.tar.bz2" '61a0b0371b54554c65068f994c83de482e78928fa9d0b7dfb7c35a451595e7fb'
    Expand-Package "$native\$sherpa.tar.bz2" $native @()
}

# Static libraries, so that the app only carries the functions it calls.
$opencv = "$native\opencv-static"
if (Test-Path -LiteralPath "$opencv\staticlib\opencv_core4120.lib") { return }
$source = "$native\opencv"
$build = "$native\build-opencv"
if (!(Test-Path -LiteralPath "$source\.git")) {
    Invoke-Tool git @('clone','--depth','1','--branch','4.12.0','https://github.com/opencv/opencv.git',$source)
}
if ((git -C $source rev-parse HEAD) -ne '49486f61fb25722cbcf586b7f4320921d46fb38e') { throw 'Unexpected OpenCV revision' }
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -prerelease -products '*' -property installationPath
$cmake = "$vs\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
if (!(Test-Path -LiteralPath $cmake)) { $cmake = (Get-Command cmake.exe).Source }
# Rust uses the shared C runtime, and so must this.
Invoke-Tool $cmake @('-S',$source,'-B',$build,'-A','x64',"-DCMAKE_INSTALL_PREFIX=$opencv",
    '-DBUILD_LIST=core,imgproc,imgcodecs,videoio','-DBUILD_opencv_world=OFF','-DBUILD_SHARED_LIBS=OFF',
    '-DBUILD_WITH_STATIC_CRT=OFF','-DWITH_ADE=OFF','-DBUILD_EXAMPLES=OFF','-DBUILD_TESTS=OFF','-DBUILD_PERF_TESTS=OFF',
    '-DBUILD_opencv_apps=OFF','-DBUILD_JAVA=OFF','-DBUILD_opencv_python3=OFF','-DWITH_IPP=OFF',
    '-DWITH_ITT=OFF','-DWITH_FFMPEG=OFF','-DWITH_MSMF=ON','-DWITH_DSHOW=ON','-DWITH_OPENCL=OFF',
    '-DWITH_OPENEXR=OFF','-DWITH_TIFF=OFF','-DWITH_WEBP=OFF','-DWITH_JASPER=OFF','-DWITH_AVIF=OFF',
    '-DWITH_PNG=OFF','-DWITH_OPENJPEG=OFF','-DWITH_PROTOBUF=OFF','-DBUILD_JPEG=ON','-DBUILD_ZLIB=ON','-DCPU_DISPATCH=AVX2')
Invoke-Tool $cmake @('--build',$build,'--config','Release','--target','INSTALL','--parallel')
Remove-Item -Recurse -Force -LiteralPath $build
