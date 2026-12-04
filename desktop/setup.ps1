$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$python = Join-Path $root ".venv/Scripts/python.exe"
if (-not (Test-Path -LiteralPath $python)) {
    & py -3.11 -m venv (Join-Path $root ".venv")
    if ($LASTEXITCODE -ne 0) { throw "Install 64-bit Python 3.11 with the Windows Python launcher." }
}
& $python -m pip install -r (Join-Path $PSScriptRoot "sensors/requirements.txt")
if ($LASTEXITCODE -ne 0) { throw "Sensor dependencies could not be installed." }
& $python (Join-Path $root "tools/cv_lab/models.py")
if ($LASTEXITCODE -ne 0) { throw "Document detector setup failed." }
& $python (Join-Path $PSScriptRoot "sensors/wake.py")
if ($LASTEXITCODE -ne 0) { throw "Wake word model setup failed." }
& cargo build --locked --manifest-path (Join-Path $PSScriptRoot "Cargo.toml")
if ($LASTEXITCODE -ne 0) { throw "Rust build failed." }
