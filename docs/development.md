# Development Guide

**English** · [简体中文](development.zh-CN.md)

## Architecture

StudyPal is a single Rust binary built with [Tauri 2](https://tauri.app/):

| Part | Location | Notes |
| --- | --- | --- |
| Window, commands, cloud client | `src/` | `chat.rs` (text Q&A, PDFs), `session.rs` (live sessions), `cloud.rs` (chat/ASR/TTS streaming), `credentials.rs` (Windows Credential Manager), `math_speech.rs` (speakable math) |
| Capture process | `src/sensors/` | The same binary started with `--sensors`. Media Foundation camera, WASAPI microphone, OpenCV paper tracking, ONNX Runtime hand models, sherpa-onnx wake words, WebRTC VAD. Talks to the app over JSON lines on stdin/stdout |
| UI | `frontend/` | Plain JavaScript and CSS served directly by Tauri — no bundler. Strict CSP, no remote resources |
| Vendor bundle | `richtext/` | Builds `frontend/vendor/` (markdown-it, KaTeX, Material Web) with esbuild |
| Tests | `tests/`, `src/sensors/tests.rs` | Node scripts drive the real WebView2 over the DevTools protocol; Rust unit tests cover parsing, timing and vision helpers |

## Prerequisites (Windows x64)

- Rust stable with the MSVC toolchain (`rustup default stable-x86_64-pc-windows-msvc`)
- Visual Studio 2022 Build Tools with *Desktop development with C++* and a Windows SDK
- CMake 3.24+
- LLVM/Clang 19 or newer (needed by the `opencv` crate's bindings generator)
- Git, `curl.exe` and `tar.exe` (included in Windows 10/11)
- Microsoft Edge WebView2 Runtime
- Node.js 20+ and pnpm — only for packaging, regression tests and rebuilding `frontend/vendor`

Make sure `cmake.exe`, `clang.exe` and `cargo.exe` are on `PATH` in PowerShell, or set `LIBCLANG_PATH` to the folder containing `libclang.dll`.

## Build and run

```powershell
.\setup.ps1
.\start.cmd
```

On first run `setup.ps1`:

1. downloads the vision and wake-word models and verifies each SHA-256;
2. clones OpenCV 4.12.0 at a pinned commit and builds a trimmed `opencv_world` DLL;
3. builds the debug binary and copies the runtime DLLs next to it.

Models and the native build cache live in `local-data/`, which is git-ignored. Later runs only rebuild what changed.

| Command | Result |
| --- | --- |
| `.\setup.ps1` | Debug build in `target\debug\` |
| `.\setup.ps1 -Release` | Self-contained release folder in `target\release\` (DLLs + `models\`) |
| `.\setup.ps1 -Package` | NSIS installer in `target\release\bundle\nsis\` |
| `.\setup.ps1 -Test` | Build and run the Rust unit tests |
| `.\setup.ps1 -Fixtures` | Generate speech and video fixtures for the replay tests |

## Configuration for development

- **API key:** set `DEEPSEEK_API_KEY`, or save a key in **Settings → API**. Debug builds additionally read `DEEPSEEK_API_KEY=…` from `.env.local` or a bare key from `API_KEY.txt` in the repository root. Both files are git-ignored, and this lookup is compiled out of release builds.
- **Camera rotation:** `STUDYPAL_CAMERA_ROTATION` = `0`, `90` (default), `180` or `270`.
- **Test inputs:** `STUDYPAL_TEST_WAV`, `STUDYPAL_TEST_FOLLOW_WAV` and `STUDYPAL_TEST_VIDEO` replace the microphone/camera with recorded files; they are used by the regression suite.

## Vision workbench

```powershell
.\start.cmd --cv-lab
```

The workbench shares the app's camera, paper-tracking, hand-inference and perspective-mapping code. Pick a camera in the top-right corner. The left side always shows the raw frame with the paper outline and hand markers; the five tabs show the flattened document and edges, hand and fingertip, the square ROI, the full page with crosshair and ROI box, and a two-second auto-capture.

Auto-capture only runs on its tab and takes one set per dwell. Each set contains `document.png`, `roi.png` and `coordinates.json`. Debug builds save to `local-data/captures`; installed builds save to `%LOCALAPPDATA%\com.studypal.tutor\captures`.

## Regression tests

```powershell
.\setup.ps1 -Test -Fixtures
node tests/replay.mjs
node tests/smoke.mjs settings
node tests/smoke.mjs workspace
node tests/smoke.mjs interface
node tests/smoke.mjs training
node tests/smoke.mjs lab
```

- `-Fixtures` synthesises Chinese and English WAV clips with the installed Windows voices (requires the zh-CN and en-US speech packs) and renders an MJPEG worksheet video with a fingertip.
- `replay` checks bilingual wake words, end-of-speech, the full page and the fingertip ROI.
- `workspace` uses a local mock service to cover PDFs, text/voice Q&A, history, device toggles and cancellation.
- `settings` uses an isolated WebView2 profile to check labels, persistence and key masking.
- Set `STUDYPAL_TEST_EXE` to run the same checks against an installed build.

Some suites touch real hardware or paid APIs — run them one at a time and only when you mean to:

| Suite | Uses |
| --- | --- |
| `fps`, `devices` | The real camera and microphone |
| `zh`, `en`, `follow`, `text` | The configured DeepSeek service (billed) |
| `hardware` | Speakers, microphone, camera and the cloud service (billed) |

## Rebuilding the vendor bundle

`frontend/vendor/` is committed so the app builds without Node. To update it:

```powershell
cd richtext
pnpm install --frozen-lockfile
pnpm build
```

This regenerates `frontend/vendor/*` and `LICENSES.txt`. Commit the result together with the lockfile change.

## Releasing

1. Bump `version` in `Cargo.toml` (and `Cargo.lock`, via `cargo check`).
2. Commit to `dev`, verify, then fast-forward `main`.
3. Push a tag `vX.Y.Z`. The [release workflow](../.github/workflows/release.yml) builds the installer on a Windows runner, computes its SHA-256 and publishes a GitHub Release.

The same workflow also builds (without publishing) on every code push to `main`, which keeps the shared Rust cache warm so a tag build takes about 15 minutes. OpenCV is not compiled there: it comes from a prebuilt SDK attached to the `deps-opencv-4.12.0` pre-release. After changing the OpenCV version or flags in `setup.ps1`, run the [OpenCV SDK workflow](../.github/workflows/opencv-sdk.yml) by hand and copy the SHA-256 from its summary into `OPENCV_SDK_SHA256` in `release.yml`.

## Code style

- Rust: `cargo fmt` and `cargo clippy`.
- JavaScript/CSS: keep the existing plain-ES style; no new runtime dependencies or remote resources (the CSP forbids them).
- Every user-facing string needs a Chinese source and an English entry in `frontend/locale.js`.
