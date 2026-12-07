[CmdletBinding()]
param([switch]$Package, [switch]$Release, [switch]$Test, [switch]$Fixtures, [switch]$OpenCvOnly, [switch]$ModelsOnly)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$cache = Join-Path $PSScriptRoot 'local-data/native-build'
$models = Join-Path $PSScriptRoot 'local-data/models'
New-Item -ItemType Directory -Force $cache,$models | Out-Null

function Run([string]$Exe, [string[]]$Arguments) {
    Write-Host "Running $Exe"
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe failed ($LASTEXITCODE)" }
}
function Fetch([string]$File,[string]$Url,[string]$Hash) {
    if ((Test-Path -LiteralPath $File) -and (Get-FileHash -LiteralPath $File).Hash -eq $Hash) { return }
    $temp = "$File.$([Guid]::NewGuid()).tmp"
    try {
        Run curl.exe @('--fail','--location','--retry','3','--output',$temp,$Url)
        if ((Get-FileHash -LiteralPath $temp).Hash -ne $Hash) { throw "Checksum mismatch for $Url" }
        Move-Item -Force -LiteralPath $temp -Destination $File
    } finally { if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp } }
}
$zoo='https://media.githubusercontent.com/media/opencv/opencv_zoo/48b10fa505aeb51fbd127fc60a5c660040e823b7/models'
Fetch "$models/palm_detection_mediapipe_2023feb.onnx" "$zoo/palm_detection_mediapipe/palm_detection_mediapipe_2023feb.onnx" '78ff51c38496b7fc8b8ebdb6cc8c1abb02fa6c38427c6848254cdaba57fcce7c'
Fetch "$models/handpose_estimation_mediapipe_2023feb.onnx" "$zoo/handpose_estimation_mediapipe/handpose_estimation_mediapipe_2023feb.onnx" 'db0898ae717b76b075d9bf563af315b29562e11f8df5027a1ef07b02bef6d81c'
Fetch "$models/yolo_doc_v1.onnx" 'https://huggingface.co/7rplus/pagescan-weights/resolve/045db66468235bebc541a2ba3b78d201e3ec6252/yolo_doc_v1.onnx' 'ff0764cfadd1b69c9eabb9a60b99e0e78532e73299b220ae10b7f5f1fcee5083'
Fetch "$models/pp_lcnet_x1_0_doc_ori.onnx" 'https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx/resolve/7330ab7039123e46af2dc03154b9969aa412c61d/inference.onnx' 'af9a0a4f317ff0709ce752067807f819cb15d883f8ecad89f28df1c6ee2d9c92'
$kws = 'sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20'
Fetch "$models/$kws.tar.bz2" "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/$kws.tar.bz2" '68447f4fbc67e70eee3a93961f36e81e98f47aef73ce7e7ca00885c6cd3616a6'
$voiceFiles = @('en.phone','tokens.txt') + @('encoder','decoder','joiner' | ForEach-Object { "$_-epoch-13-avg-2-chunk-8-left-64.onnx" })
# The Windows Server 2022 runner's inbox tar hangs on this bzip2 archive.
# Unpack both layers with 7-Zip when available. Desktop Windows also has bsdtar.
$members = @($voiceFiles | ForEach-Object { "$kws/$_" })
$sevenZip = Get-Command 7z.exe -ErrorAction SilentlyContinue
if ($sevenZip) {
    $staging = New-Item -ItemType Directory (Join-Path $cache ([guid]::NewGuid().ToString()))
    $tarball = Join-Path $staging.FullName "$kws.tar"
    try {
        Run $sevenZip.Source @('e','-y','-bso0',"-o$($staging.FullName)","$models/$kws.tar.bz2")
        Run $sevenZip.Source (@('x','-y','-bso0',"-o$models",$tarball) + $members)
    } finally {
        [IO.File]::Delete($tarball)
        [IO.Directory]::Delete($staging.FullName)
    }
} else {
    Push-Location -LiteralPath $models
    try {
        Run (Join-Path $env:SystemRoot 'System32/tar.exe') (@('-xf', "./$kws.tar.bz2") + $members)
    } finally { Pop-Location }
}
if ($ModelsOnly) { return }
$source = Join-Path $cache 'opencv'
$sdk = Join-Path $cache 'sdk-small'
$dll = "$sdk/x64/vc17/bin/opencv_world4120.dll"
if (!(Test-Path -LiteralPath $dll)) {
    if (!(Test-Path -LiteralPath "$source/.git")) {
        Run git @('clone','--depth','1','--branch','4.12.0','https://github.com/opencv/opencv.git',$source)
    }
    if ((git -C $source rev-parse HEAD) -ne '49486f61fb25722cbcf586b7f4320921d46fb38e') { throw 'Unexpected OpenCV revision' }
    $cmake = (Get-Command cmake.exe -ErrorAction Stop).Source
    $flags = @('-G','Visual Studio 17 2022','-A','x64',"-DCMAKE_INSTALL_PREFIX=$sdk",
        '-DBUILD_LIST=core,imgproc,imgcodecs,videoio,highgui,world','-DBUILD_opencv_world=ON',
        '-DBUILD_SHARED_LIBS=ON','-DBUILD_EXAMPLES=OFF','-DBUILD_TESTS=OFF','-DBUILD_PERF_TESTS=OFF',
        '-DBUILD_opencv_apps=OFF','-DBUILD_JAVA=OFF','-DBUILD_opencv_python3=OFF','-DWITH_IPP=OFF',
        '-DWITH_ITT=OFF','-DWITH_FFMPEG=OFF','-DWITH_MSMF=ON','-DWITH_DSHOW=ON','-DWITH_OPENCL=OFF',
        '-DWITH_OPENEXR=OFF','-DWITH_TIFF=OFF','-DWITH_WEBP=OFF','-DWITH_JASPER=OFF','-DWITH_AVIF=OFF',
        '-DWITH_PNG=OFF','-DWITH_OPENJPEG=OFF','-DCPU_DISPATCH=AVX2')
    Run $cmake (@('-S',$source,'-B',"$cache/obj-small") + $flags)
    Run $cmake @('--build',"$cache/obj-small",'--config','Release','--target','INSTALL','--parallel','6')
}
if ($OpenCvOnly) { return }
# sherpa-onnx native libraries. Pinned and unpacked outside target/ so builds that reuse a
# cached target/ (whose build-script side effects are gone) still find them.
$sherpa = 'sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-lib'
$sherpaLib = Join-Path $cache "$sherpa/lib"
if (!(Test-Path -LiteralPath "$sherpaLib/sherpa-onnx-c-api.lib")) {
    Fetch "$cache/$sherpa.tar.bz2" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/$sherpa.tar.bz2" '61a0b0371b54554c65068f994c83de482e78928fa9d0b7dfb7c35a451595e7fb'
    if ($sevenZip) {
        Run $sevenZip.Source @('e','-y','-bso0',"-o$cache","$cache/$sherpa.tar.bz2")
        Run $sevenZip.Source @('x','-y','-bso0',"-o$cache","$cache/$sherpa.tar")
        [IO.File]::Delete("$cache/$sherpa.tar")
    } else {
        Push-Location -LiteralPath $cache
        try { Run (Join-Path $env:SystemRoot 'System32/tar.exe') @('-xf', "./$sherpa.tar.bz2") } finally { Pop-Location }
    }
}
$env:SHERPA_ONNX_LIB_DIR = $sherpaLib
$env:OPENCV_INCLUDE_PATHS="$sdk/include"
$env:OPENCV_LINK_PATHS="$sdk/x64/vc17/lib"
$env:OPENCV_LINK_LIBS='opencv_world4120'
if (!$env:LIBCLANG_PATH) { $env:LIBCLANG_PATH = Split-Path (Get-Command clang.exe).Source }
$env:PATH="$env:LIBCLANG_PATH;$sdk/x64/vc17/bin;$env:PATH"
$mode = if ($Package -or $Release) { 'release' } else { 'debug' }
$arguments = @('build','--locked')
if ($mode -eq 'release') { $arguments += '--release' }
if ($Package) {
    Run pnpm.cmd @('dlx','@tauri-apps/cli@2.13.0','build','--no-bundle','--','--locked')
} else { Run cargo $arguments }
$bin = Join-Path $PSScriptRoot "target/$mode"
Copy-Item -Force -LiteralPath $dll -Destination $bin
# Do not rely on the sherpa-onnx build script having copied these on this run.
Copy-Item -Force -Path "$sherpaLib/*.dll" -Destination $bin
if ($Test -or $Fixtures) {
    # Cargo can place test executables in a nested build directory. Windows
    # must resolve our ONNX Runtime beside the executable before its system copy.
    $messages = & cargo test --locked --no-run --message-format=json
    if ($LASTEXITCODE) { throw 'Could not build regression tests' }
    $tests = @($messages | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.profile.test -and $_.executable })
    if (!$tests.Count) { throw 'No Rust test executable found' }
    foreach ($item in $tests) {
        $directory = Split-Path $item.executable
        foreach ($file in 'opencv_world4120.dll','onnxruntime.dll','sherpa-onnx-c-api.dll') {
            Copy-Item -Force -LiteralPath "$PSScriptRoot/target/debug/$file" -Destination $directory
        }
        if ($Fixtures) { Run $item.executable @('sensors::tests::make_sheet','--ignored') }
        if ($Test) { Run $item.executable @() }
    }
    if ($Fixtures) { & "$PSScriptRoot/tests/fixtures.ps1" }
}
if ($mode -eq 'debug') { return }

# Stage only files consumed at run time. Release builds work offline even away from the checkout.
$dlls = @('opencv_world4120.dll','onnxruntime.dll','sherpa-onnx-c-api.dll')
$locator = "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe"
$vs = & $locator -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$crt = Get-ChildItem "$vs/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT" -Directory | Sort-Object FullName -Descending | Select-Object -First 1
foreach ($file in @('msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll','concrt140.dll')) {
    Copy-Item -Force -LiteralPath (Join-Path $crt.FullName $file) -Destination $bin
    $dlls += $file
}
$resources=@{}
foreach ($file in $dlls) { $resources["target/$mode/$file"]=$file }
$weights = @('yolo_doc_v1.onnx','pp_lcnet_x1_0_doc_ori.onnx','handpose_estimation_mediapipe_2023feb.onnx','palm_detection_mediapipe_2023feb.onnx') + @($voiceFiles | ForEach-Object { "$kws/$_" })
foreach ($file in $weights) {
    $dest = "$bin/models/$file"
    New-Item -ItemType Directory -Force (Split-Path $dest) | Out-Null
    Copy-Item -Force -LiteralPath "$models/$file" -Destination $dest
    $resources["target/$mode/models/$file"]="models/$file"
}
if ($Package) {
    $resources['licenses/']='licenses/'
    $config = @{ bundle=@{ active=$true; targets=@('nsis'); publisher='StudyPal'; resources=$resources;
        windows=@{ webviewInstallMode=@{type='downloadBootstrapper';silent=$true};
        nsis=@{ compression='lzma'; languages=@('SimpChinese','English');installerIcon='icons/icon.ico' } } } }
    if ($env:TAURI_SIGNING_PRIVATE_KEY) {
        $config.bundle.createUpdaterArtifacts = $true
    } else {
        Write-Warning 'No updater signing key. Building the regular Windows installer.'
    }
    $overlay=Join-Path $cache 'installer.json'
    [IO.File]::WriteAllText($overlay,($config | ConvertTo-Json -Depth 8))
    Run pnpm.cmd @('dlx','@tauri-apps/cli@2.13.0','bundle','--config',$overlay,'--bundles','nsis')
}
