"""Build the x64 NSIS installer using the environment prepared by setup.ps1."""
import base64
import hashlib
import json
import os
from importlib.metadata import distribution
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
from urllib.request import urlopen
from zipfile import ZipFile

from packaging.requirements import Requirement
from packaging.utils import canonicalize_name

DESKTOP = Path(__file__).resolve().parent
ROOT = DESKTOP.parent
CACHE = ROOT / "local-data"
PYTHON_ARCHIVE = "python-3.11.9-embed-amd64.zip"
PYTHON_SHA = "009d6bf7e3b2ddca3d784fa09f90fe54336d5b60f0e0f305c37f400bf83cfd3b"


def verified_download(path, url, digest):
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists() and hashlib.sha256(path.read_bytes()).hexdigest() == digest:
        return path
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        stage = Path(out.name)
    try:
        with urlopen(url, timeout=90) as source, stage.open("wb") as out:
            shutil.copyfileobj(source, out)
        if hashlib.sha256(stage.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Checksum mismatch: {url}")
        stage.replace(path)
    finally:
        stage.unlink(missing_ok=True)
    return path


def copy_packages(python):
    requirements = []
    for file in (ROOT / "tools/cv_lab/requirements.txt", DESKTOP / "sensors/requirements.txt"):
        requirements.extend(Requirement(line) for line in file.read_text().splitlines()
                            if line.strip() and not line.startswith(("#", "-r")))
    copied = set()
    while requirements:
        req = requirements.pop()
        name = canonicalize_name(req.name)
        if req.marker and not req.marker.evaluate():
            continue
        dist = distribution(name)
        if dist.version not in req.specifier:
            raise ValueError(f"Build environment has {name} {dist.version}, requires {req}")
        if name in copied:
            continue
        copied.add(name)
        for dep in map(Requirement, dist.requires or ()):
            # JAX is used by MediaPipe's GenAI weight converter. StudyPal uses Hands.
            if name != "mediapipe" or dep.name not in {"jax", "jaxlib"}:
                requirements.append(dep)
        for entry in dist.files:
            parts = entry.parts
            if entry.suffix == ".pyc" or "__pycache__" in parts or entry.name in {
                "RECORD", "direct_url.json", "INSTALLER", "REQUESTED"
            }:
                continue
            if ".." in parts:
                if parts[:-1] != ("..", "..", "Scripts") or entry.suffix != ".dll":
                    continue
                target = python / entry.name
            else:
                target = python / "Lib/site-packages" / entry
            data = Path(dist.locate_file(entry)).read_bytes()
            if not entry.hash or entry.hash.mode != "sha256":
                raise ValueError(f"Missing wheel checksum for {entry}")
            digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).decode().rstrip("=")
            if digest != entry.hash.value:
                raise ValueError(f"Installed file differs from the wheel: {entry}")
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)


def stage_runtime(runtime):
    python = runtime / "python"
    archive = verified_download(CACHE / PYTHON_ARCHIVE,
                                "https://www.python.org/ftp/python/3.11.9/" + PYTHON_ARCHIVE,
                                PYTHON_SHA)
    with ZipFile(archive) as package:
        package.extractall(python)
    (python / "python311._pth").write_text(
        "python311.zip\n.\nLib/site-packages\n../desktop/sensors\n", encoding="ascii")
    locator = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    vs = subprocess.check_output([locator, "-latest", "-products", "*", "-requires",
                                  "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                                  "-property", "installationPath"], text=True).strip()
    crt = max((Path(vs) / "VC/Redist/MSVC").glob("*/x64/Microsoft.VC*.CRT"),
              key=lambda p: tuple(map(int, p.parents[1].name.split("."))))
    for dll in crt.glob("*.dll"):
        shutil.copy2(dll, python)
    sensors = DESKTOP / "sensors"
    host = python / "studypal-sensors.exe"
    subprocess.run(["rustc", str(sensors / "windows_host.rs"), "-O",
                    "-C", "link-arg=/MANIFEST:EMBED",
                    "-C", f"link-arg=/MANIFESTINPUT:{sensors / 'windows_host.manifest'}",
                    "-C", "debuginfo=0", "-C", "link-arg=/DEBUG:NONE", "-o", str(host)], check=True)
    copy_packages(python)
    for directory, names in {
        "desktop/sensors": ["devices", "pdf_pages", "vision", "wake", "worker"],
        "tools/cv_lab": ["cameras", "document", "models", "pointing", "workflow"],
    }.items():
        (runtime / directory).mkdir(parents=True)
        for name in names:
            shutil.copy2(ROOT / directory / (name + ".py"), runtime / directory)

    sys.path[:0] = [str(ROOT / "tools/cv_lab"), str(DESKTOP / "sensors")]
    import models
    import wake
    model_dir = runtime / "local-data/models"
    model_dir.mkdir(parents=True)
    shutil.copy2(verified_download(models.MODEL, models.URL, models.DIGEST), model_dir)
    archive_name = wake.NAME + ".tar.bz2"
    archive = verified_download(CACHE / "models" / archive_name,
                                "https://github.com/k2-fsa/sherpa-onnx/releases/download/kws-models/"
                                + archive_name, wake.SHA256)
    wake_dir = model_dir / wake.NAME
    wake_dir.mkdir()
    with tarfile.open(archive) as bundle:
        for name in [*wake.WEIGHTS, "tokens.txt", "en.phone"]:
            with bundle.extractfile(wake.NAME + "/" + name) as source, (wake_dir / name).open("wb") as out:
                shutil.copyfileobj(source, out)
    (model_dir / "SOURCES.txt").write_text(
        "Document detection weights: 7R+ GmbH, Apache License 2.0.\n" + models.URL + "\n"
        "Apache License 2.0 is included in python/Lib/site-packages/mediapipe-0.10.21.dist-info/LICENSE.\n"
        "Bilingual keyword spotter: https://github.com/k2-fsa/sherpa-onnx/releases/tag/kws-models\n"
        + wake.NAME + "\n", encoding="utf8")
    # Exercise the isolated interpreter before spending time building an installer.
    subprocess.run([host, "-B", "-X", "utf8", "-c",
                    "import vision, pdf_pages; from pointing import Hands; from models import DocumentProposals; "
                    "from wake import WakeDetector; Hands().close(); DocumentProposals(); WakeDetector('小派','Hey Pal')"],
                   cwd=runtime, check=True)


def main():
    if sys.platform != "win32" or sys.version_info[:2] != (3, 11) or sys.maxsize <= 2**32:
        raise SystemExit("Use the Windows x64 Python 3.11 environment created by desktop/setup.ps1")
    target = DESKTOP / "target"
    target.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=target, prefix="nsis-") as temp:
        stage = Path(temp)
        runtime = stage / "runtime"
        stage_runtime(runtime)
        config = {"bundle": {"active": True, "targets": ["nsis"], "publisher": "StudyPal",
                  "resources": {runtime.relative_to(DESKTOP).as_posix() + "/": "runtime/"},
                  "windows": {"webviewInstallMode": {"type": "downloadBootstrapper", "silent": True},
                              "nsis": {"installMode": "currentUser", "compression": "zlib",
                                       "languages": ["SimpChinese", "English"],
                                       "installerIcon": "icons/icon.ico"}}}}
        overlay = stage / "bundle.json"
        overlay.write_text(json.dumps(config), encoding="utf8")
        subprocess.run([shutil.which("pnpm.cmd") or "pnpm", "dlx", "@tauri-apps/cli@2.13.0",
                        "build", "--config", str(overlay), "--bundles", "nsis", "--", "--locked"],
                       check=True, cwd=DESKTOP)


if __name__ == "__main__":
    main()
