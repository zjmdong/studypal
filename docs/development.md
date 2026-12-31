# Development Guide

**English** · [简体中文](development.zh-CN.md)

## Architecture

StudyPal has one Rust backend and a native interface for each system. The backend is a library, `studypal_core`. The interface calls its commands and receives its events through a few C functions in `src/lib.rs`.

| Part | Location | Notes |
| --- | --- | --- |
| Backend | `src/` | `chat.rs` (text Q&A, PDFs), `session.rs` (live sessions), `tutor_turn.rs` (runs each question through the harness), `conversations.rs` (storage and import), `cloud.rs` (turns settings into model services), `credentials.rs` (Windows Credential Manager, macOS Keychain), `updates.rs` |
| Harness | `crates/harness/` | Context, model client, tools, speech recognition and synthesis, speakable math, SQLite storage and prompts. Pure Rust with no native libraries, so its tests run anywhere |
| Capture process | `src/sensors/` | The same program started with `--sensors`. Camera, microphone, OpenCV paper tracking, ONNX Runtime hand models, sherpa-onnx wake words, WebRTC VAD. Talks to the app over JSON lines on stdin/stdout |
| Command host, updater | `crates/host/`, `crates/host-macros/`, `crates/updater/` | Commands, events and paths for the backend, and signed updates. Names and package formats follow Tauri, which hosted versions before 0.4.0, so those can still update |
| Mac app | `macos-app/` | SwiftUI. See its [README](../macos-app/README.md) |
| Windows app | `windows-app/` | WinUI 3 and C#, compiled ahead of time. See its [README](../windows-app/README.md) |
| Shared pictures | `assets/`, `icons/` | Logos, sample worksheets, the typeface, and the icon set both apps are built from (`icons/interface.txt`) |

## macOS (Apple Silicon)

You need Xcode 26 or later, Rust stable, CMake and Ninja.

```sh
bash setup.sh                  # once: models, sherpa-onnx, a static OpenCV
bash macos-app/build.sh        # builds the app and prints its path
bash macos-app/build.sh test   # backend tests, then Swift tests
```

Or open `macos-app/StudyPal.xcodeproj` and press Run. The deployment target is macOS 13.0.

## Windows x64

You need Visual Studio 2026 with the workloads *WinUI application development*, *.NET desktop development* and *Desktop development with C++*, Rust stable with the MSVC toolchain, LLVM/Clang 19 or newer, Git and Python 3. The setup program also needs NSIS 3.

```powershell
.\setup.ps1                    # once: models, sherpa-onnx, a static OpenCV
.\windows-app\build.ps1 run    # builds and starts the app
.\windows-app\build.ps1 test   # tests of the backend, the formula library and the interface
```

Or open `windows-app\StudyPal.sln`, choose `x64` and press F5.

Both setup scripts verify each download against a SHA-256 and build OpenCV 4.12.0 from a pinned commit. Everything goes to `local-data/`, which is git-ignored.

## Configuration for development

- **Own data:** development builds use other identifiers (`com.studypal.mac`, `com.studypal.windows`), other data folders and other credential entries than the released app, and do not look for updates.
- **API key:** set `DEEPSEEK_API_KEY`, or save a key in **Settings → API**. Debug builds also read `DEEPSEEK_API_KEY=…` from `.env.local` or a bare key from `API_KEY.txt` in the repository root. Both files are git-ignored, and this lookup is compiled out of release builds.
- **Test inputs:** in debug builds, `STUDYPAL_TEST_DATA_DIR` moves all data to another folder and keeps keys in memory. `STUDYPAL_TEST_WAV`, `STUDYPAL_TEST_FOLLOW_WAV` and `STUDYPAL_TEST_VIDEO` replace the microphone and the camera with recordings.

## Tests

| Command | Covers |
| --- | --- |
| `cargo test -p studypal-harness` | The harness. Needs no models or native libraries |
| `macos-app/build.sh test`, `windows-app\build.ps1 test` | The backend and the interface |
| `macos-app/tour.sh <folder>`, `windows-app\build.ps1 tour <folder>` | Walks through the app on throwaway data and a local stand-in service, checks it and saves pictures |
| `macos-app/update-test.sh <folder>` | Damaged, incomplete and cancelled updates, then a real one, with a throwaway key |

Tests marked `#[ignore]` call paid services or need extra files. Run them one at a time and only when you mean to. For example, to check OpenCode Go models, set `OPENCODE_GO_KEY` and `STUDYPAL_GO_MODELS=kimi-k3,glm-5.3` (or `all`) and run `cargo test every_opencode_go_model -- --ignored --nocapture`. It uses synthetic data and an isolated database, and spends about 20 requests of your subscription for each model. What each model accepts is kept in `crates/harness/src/llm/opencode.rs`; the list used offline is `opencode-models.json` beside it.

On every pull request, `checks.yml` checks the format of all Rust code, lints and tests the harness, and scans the history for secrets. `release.yml` builds and tests both apps on pushes to `dev` and `main` and keeps the packages for seven days.

## Markdown and formulas on the Mac

`macos-app/richtext/dist` is committed, so the app builds without Node. To update it:

```sh
cd macos-app/richtext
pnpm install --frozen-lockfile
pnpm build
```

Commit the result, with its `LICENSES.txt`, together with the lockfile change. The Windows app uses the Rust library in `windows-app/richtext` instead.

## Releasing

1. On `dev`, set the version in `Cargo.toml` and `Cargo.lock`, `windows-app/Directory.Build.props` and the Xcode project (`MARKETING_VERSION`). `scripts/check-version.sh` compares them. Update `CHANGELOG.md`, write bilingual notes in `docs/releases/vX.Y.Z.md`, then merge `dev` into `main`.
2. To rehearse a release, run **Actions → Release → Run workflow** with `test_signing`. It signs both packages, checks them against the public key in `src/update_key.pub` and writes the two update manifests as an artifact, without publishing. Other builds are not signed.
3. To publish, push the matching `vX.Y.Z` tag. The workflow uploads the packages, signatures, checksums and manifest to a draft and then publishes the release. It needs the Actions secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; the format of the signature is Tauri's.
4. The R2 mirror is optional. Create a bucket, connect `dl-sp-cf.zjmdo.com` as its public domain, and set the variables `R2_ACCOUNT_ID` and `R2_BUCKET` and the secrets `R2_ACCESS_KEY_ID` and `R2_SECRET_ACCESS_KEY`. A tag uploads the files to `studypal/vX.Y.Z/` before it replaces `studypal/latest.json`, then keeps the three newest versions and the one the manifest names. A mirror that cannot be reached gives a warning. `node --test tests/r2-retention.mjs` tests the rules.

The download sources are in `src/update_sources.json`. To write the manifests locally, run `node scripts/update-manifests.mjs X.Y.Z <output-dir> <windows-exe> <mac-app.tar.gz>` with the matching `.sig` beside each package.

A file that leaves the Windows package goes into `DeleteOldFiles` in `windows-app/installer/installer.nsi`, or it stays on the computers of the people who update.

## Code style

- Rust: `cargo fmt --all`, and no warnings from `cargo clippy --workspace --all-targets`. `macos-app/build.sh cargo …` runs cargo with the settings of the Mac build.
- Every user-facing string needs Chinese and English: `macos-app/StudyPal/Localizable.xcstrings`, and for texts only Windows has, `windows-app/Core/Strings/en.windows.json`. `build.ps1 strings` takes over the Mac app's texts.
- Icons come from `icons/interface.txt` for both apps. The READMEs of the apps say how to rebuild them.
