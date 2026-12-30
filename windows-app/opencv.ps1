# Builds OpenCV as static libraries, so that the backend only carries the functions it calls.
# build.ps1 calls this once. The shared library that setup.ps1 builds for the Tauri app stays as it is.
$ErrorActionPreference = 'Stop'
$native = Join-Path (Split-Path $PSScriptRoot) 'local-data\native-build'
$source = "$native\opencv"
$target = "$native\opencv-static"
$work = "$native\obj-static"
function Invoke-Tool([string]$Exe, [string[]]$Arguments) {
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe $($Arguments[0]) failed ($LASTEXITCODE)" }
}
if (!(Test-Path -LiteralPath "$source\.git")) {
    Invoke-Tool git @('clone','--depth','1','--branch','4.12.0','https://github.com/opencv/opencv.git',$source)
}
if ((git -C $source rev-parse HEAD) -ne '49486f61fb25722cbcf586b7f4320921d46fb38e') { throw 'Unexpected OpenCV revision' }
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -prerelease -products '*' -property installationPath
$cmake = "$vs\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe"
if (!(Test-Path -LiteralPath $cmake)) { $cmake = (Get-Command cmake.exe).Source }
# As in setup.ps1, apart from the linking. Rust uses the shared C runtime, and so must this.
Invoke-Tool $cmake @('-S',$source,'-B',$work,'-A','x64',"-DCMAKE_INSTALL_PREFIX=$target",
    '-DBUILD_LIST=core,imgproc,imgcodecs,videoio','-DBUILD_opencv_world=OFF','-DBUILD_SHARED_LIBS=OFF',
    '-DBUILD_WITH_STATIC_CRT=OFF','-DWITH_ADE=OFF','-DBUILD_EXAMPLES=OFF','-DBUILD_TESTS=OFF','-DBUILD_PERF_TESTS=OFF',
    '-DBUILD_opencv_apps=OFF','-DBUILD_JAVA=OFF','-DBUILD_opencv_python3=OFF','-DWITH_IPP=OFF',
    '-DWITH_ITT=OFF','-DWITH_FFMPEG=OFF','-DWITH_MSMF=ON','-DWITH_DSHOW=ON','-DWITH_OPENCL=OFF',
    '-DWITH_OPENEXR=OFF','-DWITH_TIFF=OFF','-DWITH_WEBP=OFF','-DWITH_JASPER=OFF','-DWITH_AVIF=OFF',
    '-DWITH_PNG=OFF','-DWITH_OPENJPEG=OFF','-DWITH_PROTOBUF=OFF','-DBUILD_JPEG=ON','-DBUILD_ZLIB=ON','-DCPU_DISPATCH=AVX2')
Invoke-Tool $cmake @('--build',$work,'--config','Release','--target','INSTALL','--parallel','8')
Remove-Item -Recurse -Force -LiteralPath $work
