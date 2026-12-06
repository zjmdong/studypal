# Changelog

All notable changes to StudyPal are documented here. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Signed Windows updates with GitHub and optional Cloudflare R2 download sources, automatic fallback, download progress and cancellation. Update prompts wait until the current live session ends.
- Release workflow signing checks and per-source manifests, with an artifact-only signing rehearsal.

## [0.1.10] - 2026-12-05

First open-source release under the Apache License 2.0.

### Added
- Independent speech recognition and speech synthesis providers: DeepSeek, Zhipu, SiliconFlow, Alibaba Cloud Bailian, Volcano Engine / Doubao or any compatible service, with presets for URL and model, connection tests and voice preview.
- Point-to-ask: hold a finger on the paper for 1.5 s to start a question without a wake word; a gesture button turns it on and off.
- Custom Chinese or English wake word, plus hands-free five-sample calibration for any wake word, stored per wake word and microphone.
- Illustrated example worksheets on the start screen.
- Session toggle for reading answers aloud.
- Open-source project files: bilingual README, user guide, development guide, contributing guide, security policy, code of conduct, issue/PR templates and an automated Windows release workflow.

### Changed
- Replaced the Python capture process with a native Rust pipeline (Media Foundation, WASAPI, OpenCV, ONNX Runtime, sherpa-onnx). The installer is fully self-contained.
- The installer now installs per machine to `%ProgramFiles%\StudyPal`.
- The About page shows the native app version.

### Fixed
- Recover a stalled wake-word enrollment and validate live sensitivity.
- Restore selected labels and saved service credentials in Settings.
- Align the wake-training header and settings typography.

### Security
- Release builds no longer read development key files; the capture process runs without `DEEPSEEK_API_KEY` in its environment.

### Removed
- The legacy prototype UI (`ui/`) and the standalone vision-lab launcher; use `start.cmd --cv-lab` instead.

## [0.1.0] - 2026-12-04

### Added
- Windows desktop app built with Tauri: text conversations with image and PDF attachments, KaTeX math and switchable tutor prompts.
- Live paper tutoring with paper detection, fingertip tracking and page/fingertip crops.
- Offline bilingual wake words (“小派”, “Hey Pal”) and end-of-speech detection.
- Configurable chat, speech recognition and speech synthesis services, with keys stored in Windows Credential Manager.
- Full Chinese and English interface, Material components and resizable study panes.
- Spoken math that reads fractions, derivatives and chain rules naturally.
- Vision workbench for inspecting each stage of the capture pipeline.

[Unreleased]: https://github.com/zjmdong/studypal/compare/v0.1.10...HEAD
[0.1.10]: https://github.com/zjmdong/studypal/compare/v0.1.0...v0.1.10
[0.1.0]: https://github.com/zjmdong/studypal/releases/tag/v0.1.0
