# Builds the Windows app. Run setup.ps1 of the repository once before, for the models and libraries.
#   build.ps1 [debug]          build the app for development and print its path
#   build.ps1 run              the same, and start it
#   build.ps1 release          the compiled program with everything beside it
#   build.ps1 test             tests of the backend, of the formula library, of the interface and of its texts
#   build.ps1 tour <folder>    walk through the app on throwaway data and save pictures of it;
#                              with -Configuration Release through the compiled one
#   build.ps1 package <folder> release build as a zip file in that folder
#   build.ps1 installer <folder> the setup program; without -Official for the present user only, under another name
#   build.ps1 strings          take over the texts of the Mac app
#   build.ps1 clean            delete what this script and Visual Studio built here
# Visual Studio calls "rust" itself while it builds the solution.
# -Official builds with the name, the data and the credentials of the released app.
# -Trial builds a third one, "StudyPal Trial", which takes updates from a source on this computer (see
# STUDYPAL_UPDATE_ENDPOINT in src/updates.rs), and -Version gives it another version.
[CmdletBinding()]
param(
    [ValidateSet('debug','run','release','test','tour','package','installer','strings','clean','rust')][string]$Command = 'debug',
    [string]$Folder,
    [string]$Configuration,
    [string]$Version,
    [switch]$Official,
    [switch]$Trial
)
$ErrorActionPreference = 'Stop'
$here = $PSScriptRoot
$root = Split-Path $here
$native = "$root\local-data\native-build"
$models = "$root\local-data\models"
$sherpa = "$native\sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-lib\lib"
$opencv = "$native\opencv-static"
$framework = 'net10.0-windows10.0.26100.0'
$installer = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer"

function Invoke-Tool([string]$Exe, [string[]]$Arguments) {
    & $Exe @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Exe $($Arguments[0]) failed ($LASTEXITCODE)" }
}
function Get-VisualStudio { & "$installer\vswhere.exe" -latest -prerelease -products '*' -property installationPath }

# What cargo needs to find the libraries, and how this build is to behave.
function Set-RustEnvironment {
    foreach ($file in "$opencv\staticlib\opencv_core4120.lib","$sherpa\sherpa-onnx-c-api.lib","$models\studypal_page_v1.onnx") {
        if (!(Test-Path -LiteralPath $file)) { throw "Missing $file. Run setup.ps1 of the repository first." }
    }
    $env:SHERPA_ONNX_LIB_DIR = $sherpa
    $env:OPENCV_INCLUDE_PATHS = "$opencv\include"
    $env:OPENCV_LINK_PATHS = "$opencv\staticlib"
    $env:OPENCV_LINK_LIBS = 'opencv_videoio4120,opencv_imgcodecs4120,opencv_imgproc4120,opencv_core4120,libjpeg-turbo,zlib'
    if (!$env:LIBCLANG_PATH) {
        $env:LIBCLANG_PATH = @("$native\llvm20\bin","$env:ProgramFiles\LLVM\bin","$(Get-VisualStudio)\VC\Tools\Llvm\x64\bin") |
            Where-Object { Test-Path -LiteralPath "$_\libclang.dll" } | Select-Object -First 1
        if (!$env:LIBCLANG_PATH) { throw 'libclang.dll not found. Install LLVM, or set LIBCLANG_PATH.' }
    }
    if ($env:PATH -notlike "$env:LIBCLANG_PATH;*") { $env:PATH = "$env:LIBCLANG_PATH;$env:PATH" }
    # The headers of Visual Studio 2026 ask for a newer clang than the one that only reads them here.
    $env:OPENCV_CLANG_ARGS = '-D_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH'
    # Credentials of a development build stay apart from those of the released app.
    if ($Official) { Remove-Item Env:STUDYPAL_KEYCHAIN -ErrorAction Ignore } else { $env:STUDYPAL_KEYCHAIN = if ($Trial) { 'StudyPal Trial' } else { 'StudyPal Development' } }
    # Only such a backend listens to STUDYPAL_UPDATE_ENDPOINT and plays the recordings of the tour.
    if ($Trial -or $Command -eq 'tour') { $env:CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS = 'true' } else { Remove-Item Env:CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS -ErrorAction Ignore }
}
# $Kind is a profile of cargo: "release" or "dev".
function Build-Rust([string]$Kind) {
    Set-RustEnvironment
    $bin = if ($Kind -eq 'dev') { 'debug' } else { $Kind }
    Push-Location -LiteralPath $root
    try {
        Invoke-Tool cargo @('rustc','--locked','--lib','--crate-type','cdylib','--profile',$Kind)
        Invoke-Tool cargo (@('build','--locked','--manifest-path',"$here\richtext\Cargo.toml") + @(if ($Kind -ne 'dev') { '--release' }))
    } finally { Pop-Location }
    Copy-Libraries "$root\target\$bin"
}
function Copy-Libraries([string]$Target) {
    foreach ($file in 'onnxruntime.dll','sherpa-onnx-c-api.dll') {
        ($file, $copy) = "$sherpa\$file","$Target\$file"
        # A running app keeps the libraries open. They hardly ever change.
        if (!(Test-Path -LiteralPath $copy) -or (Get-Item -LiteralPath $copy).Length -ne (Get-Item -LiteralPath $file).Length) { Copy-Item -Force -LiteralPath $file -Destination $copy }
    }
}
function Test-Rust {
    Set-RustEnvironment
    Push-Location -LiteralPath $root
    try {
        $messages = & cargo test --locked -p studypal -p studypal-updater --no-run --message-format=json
        if ($LASTEXITCODE -ne 0) { throw 'The backend tests do not build.' }
        foreach ($test in $messages | ConvertFrom-Json | Where-Object { $_.profile.test -and $_.executable }) {
            # Windows has an onnxruntime.dll of its own. Only one beside the program comes before it.
            Copy-Libraries (Split-Path $test.executable)
            Invoke-Tool $test.executable @()
        }
    } finally { Pop-Location }
}
function Build-Debug {
    Invoke-Tool dotnet @('build',"$here\StudyPal\StudyPal.csproj",'-c','Debug','-p:Platform=x64','-v','q','-nologo')
    "$here\StudyPal\bin\x64\Debug\$framework\win-x64\studypal.exe"
}
function Build-Release([switch]$Tour) {
    $out = "$here\out\$(if ($Tour) { 'Tour' } else { 'StudyPal' })"
    if (Test-Path -LiteralPath $out) { Remove-Item -Recurse -Force -LiteralPath $out }
    # The linker does not always notice another library by itself.
    Remove-Item -Force -ErrorAction Ignore "$root\target\release\studypal_core.dll"
    Build-Rust release
    # The native linker is looked up with vswhere.
    $env:PATH += ";$installer"
    $options = @(if ($Tour) { '-p:StudyPalTour=true' } elseif ($Official) { '-p:StudyPalOfficial=true' } elseif ($Trial) { '-p:StudyPalTrial=true' }) + @(if ($Version) { "-p:Version=$Version" })
    Invoke-Tool dotnet (@('publish',"$here\StudyPal\StudyPal.csproj",'-c','Release','-p:Platform=x64','-p:SkipRust=true','-o',$out,'-v','q','-nologo') + $options)
    Get-ChildItem -LiteralPath $out -Filter '*.pdb' | Remove-Item
    # Parts of the interface package that only a web view, a map or a designer would use, or that only compilers read.
    foreach ($name in '*.winmd','*WebView2*','Microsoft.UI.Designer.dll','Microsoft.WindowsAppRuntime.Bootstrap.dll','Microsoft.UI.Xaml\Assets\map.html') { Remove-Item -Force -Path "$out\$name" }
    # The interface has two languages. The words of the system's own controls come in ninety.
    Get-ChildItem -LiteralPath $out -Directory | Where-Object { $_.Name -notin 'en-us','zh-CN' -and (Test-Path "$($_.FullName)\Microsoft.ui.xaml.dll.mui") } | Remove-Item -Recurse -Force
    $crt = Get-ChildItem "$(Get-VisualStudio)\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory | Sort-Object FullName -Descending | Select-Object -First 1
    foreach ($file in 'msvcp140','vcruntime140','vcruntime140_1','concrt140') { Copy-Item -Force -LiteralPath "$($crt.FullName)\$file.dll" -Destination $out }
    $kws = 'sherpa-onnx-kws-zipformer-zh-en-3M-2025-12-20'
    New-Item -ItemType Directory -Force "$out\models\$kws" | Out-Null
    foreach ($file in 'en.phone','tokens.txt') { Copy-Item -LiteralPath "$models\$kws\$file" -Destination "$out\models\$kws" }
    # The weights take half the space on disk; see the script.
    foreach ($file in @('studypal_page_v1','pp_lcnet_x1_0_doc_ori','handpose_estimation_mediapipe_2023feb','palm_detection_mediapipe_2023feb') +
        @('encoder','decoder','joiner' | ForEach-Object { "$kws\$_-epoch-13-avg-2-chunk-8-left-64" })) {
        Invoke-Tool python @("$root\scripts\shrink-models.py","$models\$file.onnx","$out\models\$file.onnx") | Out-Null
    }
    Copy-Item -Recurse -LiteralPath "$root\licenses" -Destination $out
    foreach ($file in 'studypal.pri','App.xbf','Views\MainWindow.xbf','Views\SidebarView.xbf','studypal_core.dll','studypal_richtext.dll','onnxruntime.dll') {
        if (!(Test-Path -LiteralPath "$out\$file")) { throw "The build lacks $file" }
    }
    "$out\studypal.exe"
}

function Get-Version { if ($Version) { $Version } else { "$(([xml](Get-Content -LiteralPath "$here\Directory.Build.props")).Project.PropertyGroup.Version)".Trim() } }
function Build-Installer([string]$App, [string]$Target) {
    $makensis = @($env:MAKENSIS,"$env:LOCALAPPDATA\tauri\NSIS-3.13\makensis.exe","${env:ProgramFiles(x86)}\NSIS\makensis.exe") | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
    if (!$makensis) { throw 'makensis.exe not found. Install NSIS 3, or set MAKENSIS.' }
    # Everything in the package, for the script to install and to delete.
    $files = Get-ChildItem -LiteralPath $App -Recurse -File
    $folders = Get-ChildItem -LiteralPath $App -Recurse -Directory | Sort-Object { $_.FullName.Length } -Descending
    $lines = @('!macro InstallFiles')
    foreach ($group in $files | Group-Object DirectoryName) {
        $lines += "  SetOutPath `"`$INSTDIR$($group.Name.Substring($App.Length))`""
        foreach ($file in $group.Group) { $lines += "  File `"$($file.FullName)`"" }
    }
    $lines += '!macroend','!macro DeleteFiles'
    foreach ($file in $files) { $lines += "  Delete `"`$INSTDIR$($file.FullName.Substring($App.Length))`"" }
    $lines += '!macroend','!macro DeleteFolders'
    foreach ($folder in $folders) { $lines += "  RMDir `"`$INSTDIR$($folder.FullName.Substring($App.Length))`"" }
    $lines += '!macroend'
    $list = "$here\out\files.nsh"
    [IO.File]::WriteAllLines($list, $lines, [Text.UTF8Encoding]::new($true))
    ($name, $id, $mode) = if ($Official) { 'StudyPal','com.studypal.tutor','perMachine' } elseif ($Trial) { 'StudyPal Trial','com.studypal.trial','currentUser' } else { 'StudyPal Development','com.studypal.windows','currentUser' }
    $size = [int](($files | Measure-Object Length -Sum).Sum / 1KB)
    Invoke-Tool $makensis @('/V2','/INPUTCHARSET','UTF8',"/DPRODUCTNAME=$name","/DBUNDLEID=$id","/DINSTALLMODE=$mode","/DVERSION=$(Get-Version)","/DOUTFILE=$Target","/DFILES=$list","/DESTIMATEDSIZE=$size","$here\installer\installer.nsi")
}

switch ($Command) {
    'rust' { Build-Rust $(if ($Configuration -eq 'Release') { 'release' } else { 'dev' }) }
    'debug' { Build-Debug }
    'run' {
        $app = Build-Debug | Select-Object -Last 1
        Start-Process $app
    }
    'release' { Build-Release }
    'test' {
        # No test may find a real credential.
        Remove-Item Env:DEEPSEEK_API_KEY -ErrorAction Ignore
        Test-Rust
        Build-Rust dev
        Invoke-Tool cargo @('test','--locked','--manifest-path',"$here\richtext\Cargo.toml")
        Invoke-Tool dotnet @('test',"$here\Tests\StudyPal.Tests.csproj",'-nologo')
    }
    'tour' {
        if (!$Folder) { throw 'Name a folder for the pictures.' }
        New-Item -ItemType Directory -Force $Folder | Out-Null
        if ($Configuration -eq 'Release') {
            $app = Build-Release -Tour | Select-Object -Last 1
            $data = "$env:APPDATA\com.studypal.tour"
            if (Test-Path -LiteralPath $data) { Remove-Item -Recurse -Force -LiteralPath $data }
        } else {
            $app = Build-Debug | Select-Object -Last 1
            $data = Join-Path ([IO.Path]::GetTempPath()) "studypal-tour-$([Guid]::NewGuid())"
            New-Item -ItemType Directory $data | Out-Null
        }
        Remove-Item Env:DEEPSEEK_API_KEY -ErrorAction Ignore
        ($env:STUDYPAL_TOUR, $env:STUDYPAL_TEST_DATA_DIR) = ((Resolve-Path $Folder).Path, $data)
        try {
            $run = Start-Process $app -PassThru
            $null = $run.Handle
            if (!$run.WaitForExit(120000)) { $run.Kill(); throw 'The tour did not end.' }
            $run.WaitForExit()
            Get-Content -Encoding UTF8 -LiteralPath "$env:STUDYPAL_TOUR\tour.txt"
            if ($run.ExitCode) { throw "The tour failed ($($run.ExitCode))" }
        } finally {
            Remove-Item Env:STUDYPAL_TOUR,Env:STUDYPAL_TEST_DATA_DIR
            Remove-Item -Recurse -Force -ErrorAction Ignore -LiteralPath $data
        }
    }
    'package' {
        if (!$Folder) { throw 'Name a folder for the package.' }
        New-Item -ItemType Directory -Force $Folder | Out-Null
        $app = Build-Release | Select-Object -Last 1
        $zip = Join-Path (Resolve-Path $Folder).Path "StudyPal_$(Get-Version)_windows_x64$(if (!$Official) { '_dev' }).zip"
        if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip }
        Compress-Archive -Path (Split-Path $app) -DestinationPath $zip
        $zip
    }
    'installer' {
        if (!$Folder) { throw 'Name a folder for the installer.' }
        New-Item -ItemType Directory -Force $Folder | Out-Null
        $app = Split-Path (Build-Release | Select-Object -Last 1)
        # The name earlier versions expect of an update.
        $setup = Join-Path (Resolve-Path $Folder).Path "StudyPal_$(Get-Version)_x64-setup$(if (!$Official -and !$Trial) { '_dev' }).exe"
        Build-Installer $app $setup
        $setup
    }
    'strings' { Invoke-Tool dotnet @('run',"$here\strings.cs","$root\macos-app\StudyPal\Localizable.xcstrings","$here\Core\Strings\en.json") }
    'clean' {
        foreach ($name in 'StudyPal\bin','StudyPal\obj','Core\bin','Core\obj','Tests\bin','Tests\obj','richtext\target','out','.vs') {
            if (Test-Path -LiteralPath "$here\$name") { Remove-Item -Recurse -Force -LiteralPath "$here\$name" }
        }
    }
}
