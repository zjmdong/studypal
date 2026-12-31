# Changelog

All notable changes to StudyPal are documented here. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.4.0] - unreleased

### Added

- A native app for each system: SwiftUI with Liquid Glass on macOS, WinUI 3 on Windows. Both have the features of 0.3.2.
- Keyboard shortcuts for a new chat, stopping an answer, the pages and the settings.
- StudyPal's own icons, the same in both apps.

### Changed

- Settings save themselves. There is no save button any more.
- StudyPal uses much less memory when idle: about 100 MB instead of 710 MB on a Mac with memory search on, and about 45 MB instead of 130 MB on a Windows PC. The memory search model is loaded when it is first needed and released again when idle.
- Windows no longer needs WebView2.
- An update that breaks off because the connection is lost says so.

### Upgrading

- Update from within the app. Conversations, files, memories, settings, keys and trained wake words of 0.3.2 are kept.
- macOS asks once more for access to the camera, the microphone and the Keychain.

### Removed

- The web interface and the vision workbench, a tool for developers.

### Development

- The backend is one Rust library that both apps share. `setup.sh` and `setup.ps1` only prepare the models and libraries; `macos-app/build.sh` and `windows-app/build.ps1` build, test and package.
- Pushes to `dev` build and test both apps too.

## [0.3.2] - 2026-12-17

### Added

- OpenCode Go as a chat provider. Choose it in **Settings → API**, pick a model from a list fetched from OpenCode, and use the same features as with DeepSeek: thinking levels, pictures, whole PDFs, memory and long chats. Requests are adjusted to what each model accepts.
- A chat provider menu in **Settings → API** with DeepSeek, OpenCode Go and custom OpenAI-compatible services.

### Changed

- The thinking slider shows only the levels the chosen model supports.
- Sending a picture to a text-only model asks you to choose another model first, instead of failing.
- Errors about a missing subscription, a used-up quota or an unavailable model say what is wrong.

### Fixed

- A long chat's summary is kept when the model leaves out one of its fields, instead of being discarded.

## [0.3.1] - 2026-12-13

### Added

- Long-term memory. StudyPal notes where you get stuck, what you're good at, how you like to learn, habits, goals and coming events, and uses them in later lessons. Say “remember …” to save something and see what was saved, say the new version to change it, or ask it to forget. It also notes things in the background after each reply, and answers questions about a day or time of day from your notes, counting from your computer's date.
- A Memory page with notes grouped by kind and their sources. Pin, edit, delete, search, filter by project, export as Markdown or JSON, clear all, or turn memory off.
- Local memory search that mixes keywords with an on-device multilingual E5 model. The model (about 135 MB) is downloaded and verified the first time memory is used; memory works meanwhile, less precisely.
- Thinking mode. Choose the model and thinking level (off, low, high, max) from the message box; the choice is saved per chat. The thinking and each tool step are shown as they run, and can be opened afterwards.
- Reading whole PDFs on demand, up to 20 MB. The tutor reads the pages it needs instead of every page being sent as an image.
- Projects in the sidebar. Create, rename, archive and restore projects, and drag chats between them.
- A Files page listing images, PDFs, text and desk photos from your chats, with filters, search and links back to each chat.
- **Settings → Storage** limits the space files may use (2–50 GB), reminds you at 90% and asks before cleaning up old files.
- A context meter and usage numbers for each chat, with an estimated cost for DeepSeek.
- Long chats tidy themselves up: at 70% of the context, older turns become a summary in the background, and the tutor can still look back at the original turns.

### Changed

- Each chat keeps its own context, shared between typed questions and live sessions.
- Error messages from model services are clearer and say what to do next.

### Fixed

- An answer that stops arriving for 45 seconds ends with a message instead of waiting forever.
- A malformed reply is retried once before anything is shown or spoken.
- Desk photos from earlier versions are kept and shown on the Files page.

## [0.3.0] - 2026-12-11

### Added

- A modular harness that manages context, model calls, tools, speech and storage, ready for new features.
- A local database for conversations, their context and attachments, replacing browser storage and its size limit. Earlier conversations are imported once, the first time this version starts; a failed import is reported and tried again at the next launch.
- Reading aloud on request. With speech on, ask StudyPal to read a passage or dictate words. It reads the text, then goes on to speak any explanation. Available with DeepSeek chat models; reading slowly works with SiliconFlow and custom OpenAI-compatible speech services.

### Changed

- The underlying architecture is rebuilt. Existing features now run on the harness as its tools and capabilities; the interface stays the same.
- The browser copy of earlier conversations is kept for now, so you can go back to 0.2.0. Deleting an imported conversation does not remove it from that copy.
- Chat models on Alibaba Cloud Bailian are asked to answer without thinking first.

### Fixed

- After a restart, Settings shows a trained custom wake word as trained, and the default wake words as greyed out.

## [0.2.0] - 2026-12-08

### Added

- Pages are turned upright automatically, however the paper lies and however the camera is mounted. The camera preview turns with them.
- A resolution setting under the camera in **Settings → General**. It lists the modes the camera supports at 1080p or higher and 15 fps or faster, and remembers the choice for each camera. The live view shows the actual resolution and frame rate.
- Page image styles: original (default), enhanced and black and white. Enhanced evens out the lighting, whitens the paper, darkens faint writing and sharpens small writing such as exponents, while keeping coloured ink and shading.
- Automatic exposure correction on Windows. It meters only the page, so a dark desk no longer washes out white paper. The camera returns to its own automatic exposure when it closes.
- A whole-picture mode that skips page detection, searches the full view for your finger and sends the whole picture, with a fixed rotation.
- Tutor profiles. The default **Pal tutor** chooses for each question whether to give a hint, find the mistake, answer only the part you point at, teach the idea or help you review. **Hints only**, **Find mistakes only**, **Give the answer**, **Teach** and **Review** are also available as profiles you can edit or delete. Settings from earlier versions keep their own profiles.
- Replies can use headings, bold, highlights, lists and tables when the content calls for them, and stay short otherwise. Long formulas shrink to fit and code wraps, so only a table too wide for the reply scrolls.
- While StudyPal answers, the send button becomes a stop button that ends the answer and its speech.
- **Settings → About → Export diagnostic log** saves a zip with what each part of StudyPal did since it started and its CPU and memory use, and shows it in File Explorer or Finder. It never contains conversations, photos, recordings, wake words, names, service addresses or keys.
- The macOS DMG window shows how to install (drag StudyPal onto Applications), and the disk has its own icon.

### Changed

- Pages are found by a self-trained page edge detection model instead of edge and contour search. It handles patterned and light desks, clutter, several sheets, cut corners and a hand over the page, and follows the sheet you point at.
- Each question uses the sharpest picture from the moment you pointed.
- Page and hand detection work on at most 1920 pixels, so higher camera resolutions sharpen the page image without slowing detection in proportion.
- Camera analysis uses far less CPU. Idle inference threads no longer busy-wait, and while no hand is in view the page is checked about ten times a second instead of on every frame.
- `STUDYPAL_CAMERA_ROTATION` now fixes the rotation for development. Leave it unset for automatic orientation.
- The enhanced image style keeps text crisp and dark without halos, noise, lost colour or wavy edges, and removes colour casts from lamps and screens. Original stays the default.
- A live session uses about a third less CPU and about half the memory: the preview is drawn only while visible and at most 15 times a second, idle page checks are less frequent, and older frames are thinned out.
- A custom wake word replaces the default ones, which are shown greyed out and read-only. After saving a new custom word StudyPal offers to train it, and **Retrain wake words** clears all training after a confirmation.
- Formulas in maths, physics and chemistry are read aloud in natural Chinese or English.
- The end of a question is detected more patiently: pauses, breaths, sighs and slow speech no longer cut it short, while a finished question still ends quickly.
- On macOS the keychain is asked for after the camera and microphone at launch, once per update or reinstall.

### Fixed

- The interface no longer grows to gigabytes while the camera preview is shown. Preview frames reach it as raw image data and are drawn and released, instead of being copied several times as text and kept in the browser's image cache. With a 4000×3000 camera it stays flat at about half a gigabyte instead of growing.
- Reading a long answer aloud no longer stutters, crackles and then falls silent. Speech that arrives ahead of time waits in memory, and only a few seconds at a time are handed to the audio system.
- Long answers, such as a list of many formulas, no longer fail with an incomplete-reply error. Answers can be about six times longer, keep streaming in while earlier sentences are spoken, and one that still reaches the limit keeps what was already shown and says it was cut off.
- Formulas that rendered as raw LaTeX now render correctly.
- StudyPal's own voice can no longer wake it: voice wake pauses while it speaks. Stopping by hand still works.
- The first words of a question are no longer dropped.
- New replies scroll into view.
- Camera modes that Windows cannot decode, such as 12 MP MJPEG, are decoded by StudyPal. Modes above 4K that Media Foundation cannot stream, such as 4000×3000 and 4096×3072, open through DirectShow instead of stalling. If a mode still fails, the camera opens at 1080p.

## [0.1.13] - 2026-12-06

### Changed

- macOS asks for Keychain, camera and microphone access together at launch instead of during a session. All service keys share one Keychain item, so an update triggers one Keychain prompt instead of one per service.
- The macOS app icon follows the standard icon grid and matches other apps in the Dock.
- The About page shows the project tagline and a link to the GitHub repository.

## [0.1.12] - 2026-12-06

### Added

- Apple Silicon desktop builds for macOS 13 and later. The app uses PDFKit, Keychain, AVFoundation camera discovery and CoreAudio with the existing paper, hand and voice pipeline.
- On macOS, an iPhone (Continuity Camera) and its Desk View appear in the camera list.
- Ad-hoc signed DMGs, signed macOS app updates, and combined Windows/macOS manifests for GitHub and Cloudflare. Publication waits for both platform builds.
- A stop button next to the listening waveform ends the question and transcribes what was said.
- A **Listen for a follow-up after each reply** switch in voice settings.

### Changed

- End-of-speech detection follows the speaker's voice instead of overall loudness. It measures steady noise from the pauses between syllables and ignores background voices well below the speaker, so listening stops shortly after you finish even with fans, music or typing nearby.
- Listening for a follow-up after each reply is now off by default.

## [0.1.11] - 2026-12-06

### Added

- In-app Windows updates with automatic daily checks and a manual check in Settings. Prompts wait until a live session ends and offer update, postpone and skip actions.
- GitHub and Cloudflare R2 download sources with automatic fallback, progress and cancellation.
- Per-source update manifests and an artifact-only signing rehearsal. The tag workflow retains the three newest stable R2 version directories and the version referenced by the current manifest.

### Changed

- Windows builds reuse a checksum-verified OpenCV SDK and warm Rust caches. The English README now has its own demo GIF.

### Fixed

- Prevented model extraction from stalling on Windows Server runners and restored the native speech libraries when building with cached dependencies.

### Security

- The updater verifies the installer signature and signed version before installation. Production builds use HTTPS update sources.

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

[Unreleased]: https://github.com/zjmdong/studypal/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/zjmdong/studypal/compare/v0.3.2...v0.4.0
[0.3.2]: https://github.com/zjmdong/studypal/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/zjmdong/studypal/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/zjmdong/studypal/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/zjmdong/studypal/compare/v0.1.13...v0.2.0
[0.1.13]: https://github.com/zjmdong/studypal/compare/v0.1.12...v0.1.13
[0.1.12]: https://github.com/zjmdong/studypal/compare/v0.1.11...v0.1.12
[0.1.11]: https://github.com/zjmdong/studypal/compare/v0.1.10...v0.1.11
[0.1.10]: https://github.com/zjmdong/studypal/compare/v0.1.0...v0.1.10
[0.1.0]: https://github.com/zjmdong/studypal/releases/tag/v0.1.0
