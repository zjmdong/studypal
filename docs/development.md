# Development Guide

**English** · [简体中文](development.zh-CN.md)

## Architecture

StudyPal is a Rust workspace built with [Tauri 2](https://tauri.app/). It produces a single binary:

| Part | Location | Notes |
| --- | --- | --- |
| Window, commands | `src/` | `chat.rs` (text Q&A, PDFs), `session.rs` (live sessions), `tutor_turn.rs` (runs each question through the harness), `conversations.rs` (conversation storage and import), `cloud.rs` (turns settings into model services), `credentials.rs` (Windows Credential Manager) |
| Harness | `crates/harness/` | Context, model client, tools, speech recognition and synthesis, speakable math, SQLite storage and prompts. Pure Rust with no native libraries, so its tests run anywhere |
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
| `.\setup.ps1 -Test` | Build and run the app's Rust unit tests |
| `cargo test -p studypal-harness` | Run the harness tests; needs no models or OpenCV |
| `.\setup.ps1 -Fixtures` | Generate speech and video fixtures for the replay tests |

## Configuration for development

- **API key:** set `DEEPSEEK_API_KEY`, or save a key in **Settings → API**. Debug builds additionally read `DEEPSEEK_API_KEY=…` from `.env.local` or a bare key from `API_KEY.txt` in the repository root. Both files are git-ignored, and this lookup is compiled out of release builds.
- **Camera rotation:** `STUDYPAL_CAMERA_ROTATION` = `0`, `90`, `180` or `270` fixes the rotation. Unset means automatic.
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
node tests/smoke.mjs providers
node tests/smoke.mjs history
node tests/smoke.mjs lab
```

- `-Fixtures` synthesises Chinese and English WAV clips with the installed Windows voices (requires the zh-CN and en-US speech packs) and renders an MJPEG worksheet video with a fingertip.
- `replay` checks bilingual wake words, end-of-speech, the full page and the fingertip ROI.
- `workspace` uses a local mock service to cover PDFs, text/voice Q&A, history, device toggles and cancellation.
- `settings` uses an isolated WebView2 profile to check labels, persistence and key masking.
- `history` checks the import of 0.2.0 conversations and the database.
- In debug builds, smoke tests keep conversations, logs and keys away from your own: data goes to a throwaway folder under `local-data/tutor-test/` and keys live in memory only.
- Set `STUDYPAL_TEST_EXE` to test another **debug** build. Release builds ignore the test folder, so running against an installed app would write to your real conversations.

Some suites touch real hardware or paid APIs — run them one at a time and only when you mean to:

| Suite | Uses |
| --- | --- |
| `fps`, `devices` | The real camera and microphone |
| `zh`, `en`, `follow`, `text` | DeepSeek, with the key in `DEEPSEEK_API_KEY` (billed); keys saved in the app are not used |
| `hardware` | Speakers, microphone, camera and DeepSeek, with the key in `DEEPSEEK_API_KEY` (billed) |

`checks.yml` runs the harness's format, lint and tests and a secret scan on every pull request.

## Rebuilding the vendor bundle

`frontend/vendor/` is committed so the app builds without Node. To update it:

```powershell
cd richtext
pnpm install --frozen-lockfile
pnpm build
```

This regenerates `frontend/vendor/*` and `LICENSES.txt`. Commit the result together with the lockfile change.

## Releasing

1. On `dev`, update the version in `Cargo.toml` and `Cargo.lock`, update `CHANGELOG.md` and write bilingual notes in `docs/releases/vX.Y.Z.md`. Then merge `dev` into `main`.
2. To check the release pipeline, run **Actions → Release → Run workflow** on the branch. Turn on `test_signing` to verify the installer signature against the embedded public key and inspect the two source manifests in the Actions artifact. Ordinary main and manual builds produce the installer and checksum only.
3. When ready to publish, push the matching `vX.Y.Z` tag. The workflow stages the installer, detached signature, checksum and GitHub manifest in a draft before publishing the release. The signed version must match the manifest. Configure `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` as Actions secrets. Locally, `.\setup.ps1 -Package` also works without a signing key.
4. To enable the optional R2 mirror, create a bucket (suggested name `studypal-downloads`), connect `dl-sp-cf.zjmdo.com` as its public domain, and create an object read/write token scoped to that bucket. Set repository variables `R2_ACCOUNT_ID` and `R2_BUCKET` and secrets `R2_ACCESS_KEY_ID` and `R2_SECRET_ACCESS_KEY`. Tag publishing uploads immutable assets to `studypal/vX.Y.Z/` before replacing `studypal/latest.json` with no-cache. An unavailable mirror produces a workflow warning. Manual workflows never write to the bucket.

After a successful R2 manifest upload, the tag workflow keeps the three newest stable `vX.Y.Z/` directories by numeric version and the version referenced by the bucket’s `studypal/latest.json`. A rollback can therefore retain four stable versions. The workflow logs the retained directories, successful deletions and any failures. Run `node --test tests/r2-retention.mjs` to exercise the rules against a simulated bucket.

The source registry is `src/update_sources.json`. To reproduce manifest generation locally, run `node scripts/update-manifests.mjs X.Y.Z <output-dir> <windows-exe> <mac-app.tar.gz>` from the repo root with each matching `.sig` beside its update file. For a local update test, use a separate build with a disposable public key and set `STUDYPAL_UPDATE_ENDPOINT` to two comma-separated loopback manifest URLs in the debug client. Release builds accept HTTPS only.

Builds on `main` warm the shared Rust cache. If `OPENCV_SDK_SHA256` is set in `release.yml`, the workflow downloads and verifies the SDK attached to `deps-opencv-4.12.0`. With an empty hash it compiles OpenCV from source. After changing OpenCV or its build flags, refresh the SDK and pin the checksum from the [OpenCV SDK workflow](../.github/workflows/opencv-sdk.yml).

To check OpenCode Go models against the live service, set `OPENCODE_GO_KEY` and `STUDYPAL_GO_MODELS=kimi-k3,glm-5.3` (the models to check, or `all`), then run `cargo test every_opencode_go_model -- --ignored --nocapture`. It uses synthetic data and an isolated database, and covers plain answers, memory tools, pictures, each thinking level, PDF reading and chat summaries. It spends your subscription: about 20 requests for each model, and some models have a small quota. Check only the models you need, such as new ones. What each model accepts is kept in `crates/harness/src/llm/opencode.rs`; the list used offline is `opencode-models.json` beside it.

For the dual-source smoke test, use a debug 0.1.10 client built with a disposable public key and a matching signed 0.1.11-test NSIS installer. Generate the two packages in a throwaway checkout so production configuration stays intact. Set `STUDYPAL_TEST_EXE` to the debug client and `STUDYPAL_TEST_INSTALLER` to the test installer, generate the normal replay fixtures, then run `node tests/smoke.mjs updates`. It starts both HTTP mirrors on loopback and exercises the real WebView, download verification and install confirmation. The test stops before Windows requests elevation. Delete the disposable key after the run.

## Code style

- Rust: `cargo fmt --all` and `cargo clippy`. The harness must pass `cargo clippy -p studypal-harness --all-targets -- -D warnings`.
- JavaScript/CSS: keep the existing plain-ES style; no new runtime dependencies or remote resources (the CSP forbids them).
- Every user-facing string needs a Chinese source and an English entry in `frontend/locale.js`.

## Apple Silicon builds

The Release workflow uses GitHub’s **macos-15 ARM64** runner, Xcode’s SDK, native Rust, CMake, Ninja, Node and pnpm. The deployment target is macOS 13.0. The retired macos-14 runner is no longer available. From the repository root:

```sh
bash setup.sh --debug
bash setup.sh --test
bash setup.sh --release
bash setup.sh --package
```

The script verifies the model and sherpa-onnx downloads, builds OpenCV 4.12.0, and bundles the pinned dylibs under `Contents/Frameworks`. Models and localized permission strings live under `Contents/Resources`. The GUI requests camera and microphone access before launching its own executable with `--sensors`. AVFoundation opens the selected unique device ID. CoreAudio feeds the same 16 kHz audio processing as on Windows. PDFKit renders PDFs, and the login Keychain holds keys scoped to service and origin.

The Windows and macOS build jobs run in parallel. The Mac job mounts the DMG, verifies the ad-hoc signature, architecture, dependencies, models and permissions, and launches the packaged sensor self-check without hardware. A signing rehearsal also builds two disposable-key test apps, rejects a damaged payload and replaces a temporary app without restarting it. The final job verifies both signed versions and generates GitHub and Cloudflare manifests with both platform entries. Only a version tag publishes the draft, then mirrors the version files to R2 before replacing its manifest and applying retention.

**Maintainer setup after merge.** Manually run **OpenCV SDK** with **platform = macos-arm64**. It creates the non-latest prerelease `deps-opencv-4.12.0-macos-arm64`. Copy its SHA-256 from the run summary into `MACOS_SDK_SHA256` in `.github/workflows/release.yml` via PR. Until a checksum is pinned, CI compiles and caches the SDK from the pinned source.
