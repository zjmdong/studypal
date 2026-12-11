<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="frontend/assets/logo-reverse.svg">
  <img src="frontend/assets/logo-primary.svg" alt="StudyPal" height="72">
</picture>

### Point at the step. Ask out loud. Get a hint for *that* step.

A nonintrusive multi-modal AI tutor that looks at the paper you are working on.

[![Release](https://img.shields.io/github/v/release/zjmdong/studypal?style=flat-square&color=398BFF&label=release)](https://github.com/zjmdong/studypal/releases/latest)
[![License](https://img.shields.io/badge/license-Apache%202.0-2ea44f?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64%20%C2%B7%20macOS%20arm64-0078D4?style=flat-square)](#-installation)
[![Stars](https://img.shields.io/github/stars/zjmdong/studypal?style=flat-square&color=f5c518&logo=github&cacheSeconds=3600)](https://github.com/zjmdong/studypal/stargazers)

[![Rust](https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Tauri%202-24C8DB?style=flat-square&logo=tauri&logoColor=white)](https://tauri.app/)
[![OpenCV](https://img.shields.io/badge/OpenCV-5C3EE8?style=flat-square&logo=opencv&logoColor=white)](https://opencv.org/)
[![ONNX Runtime](https://img.shields.io/badge/ONNX%20Runtime-005CED?style=flat-square&logo=onnx&logoColor=white)](https://onnxruntime.ai/)

**English** · [简体中文](README.zh-CN.md)

[Download](https://github.com/zjmdong/studypal/releases/latest) · [User guide](docs/user-guide.md) · [Development](docs/development.md) · [Contributing](CONTRIBUTING.md) · [Report a bug](https://github.com/zjmdong/studypal/issues/new/choose)

<br>

<!-- Keep "www." and <picture>: without them GitHub swaps the link for an embedded player and takes over clicks on the GIF. -->
<a href="https://www.github.com/user-attachments/assets/e3cca3bb-d355-4327-bf63-a71bd2b93036"><picture><img src="docs/assets/promo-en.gif" alt="StudyPal promo highlights. Click to watch the full video" width="880"></picture></a>

<a href="https://www.github.com/user-attachments/assets/e3cca3bb-d355-4327-bf63-a71bd2b93036"><b>▶ Watch the full video (57 s, with sound)</b></a>

</div>

<br>

## ✨ Why StudyPal?

Most AI homework helpers want you to type the whole problem or photograph the page and wait for a full solution. StudyPal works the way a tutor sitting next to you does: **you keep writing on paper, point at the line you're stuck on, and ask.** It sees what your finger is on, hears the question, and replies with a short spoken hint about *that* step — not the whole answer.

<table>
<tr>
<td width="50%" valign="top">

### ☝️ Point-and-ask on real paper
A webcam finds the sheet, flattens its perspective and tracks your fingertip. Hold a finger on a spot for 1.5 s, the ring turns green, and you can just talk.

</td>
<td width="50%" valign="top">

### 🎙️ Hands-free voice
Say **“小派”** or **“Hey Pal”** — or train your own wake word with five recordings. Wake-word detection and end-of-speech detection run offline on your PC.

</td>
</tr>
<tr>
<td valign="top">

### 🧮 Math that reads well — and sounds right
Answers render with KaTeX, and the speech engine reads fractions, derivatives and formulas the way a teacher would say them.

</td>
<td valign="top">

### 🧑‍🏫 Hints, not answer dumps
The default tutor prompt nudges the next step and asks one clarifying question when your finger lands between two lines.

</td>
</tr>
<tr>
<td valign="top">

### 📎 Photos and PDFs too
No camera? Drop in a photo or a PDF worksheet and ask in text. Each PDF page becomes an image the tutor can read.

</td>
<td valign="top">

### 🔐 Local first, your own keys
Camera and microphone are processed locally. Only the question and the relevant crops are sent to the model service *you* configure. Keys are stored in Windows Credential Manager or the macOS Keychain.

</td>
</tr>
</table>

## 📸 Screenshots

<table>
<tr>
<td><img src="docs/assets/live-tutoring.png" alt="Live tutoring: paper view with fingertip ring and answer"></td>
<td><img src="docs/assets/chat.png" alt="Text chat with an attached worksheet and rendered math"></td>
</tr>
<tr>
<td align="center"><sub>Live tutoring — the paper, your fingertip and the answer side by side</sub></td>
<td align="center"><sub>Ask about a photo or PDF, get math rendered with KaTeX</sub></td>
</tr>
<tr>
<td><img src="docs/assets/bilingual.png" alt="Start screen, half in Chinese and half in English"></td>
<td><img src="docs/assets/settings.png" alt="Settings dialog"></td>
</tr>
<tr>
<td align="center"><sub>Switch the whole interface between Chinese and English</sub></td>
<td align="center"><sub>Settings for language, devices, appearance, voice and API services</sub></td>
</tr>
</table>

## 🧠 How it works

```mermaid
flowchart LR
    subgraph PC["Your computer (offline)"]
        CAM["📷 Webcam<br/>Media Foundation / AVFoundation"] --> DOC["Paper detection<br/>ONNX + OpenCV"]
        DOC --> HAND["Fingertip tracking<br/>MediaPipe hands"]
        HAND --> ROI["Page + fingertip crops"]
        MIC["🎙️ Microphone<br/>WASAPI"] --> KWS["Wake word<br/>sherpa-onnx"]
        KWS --> VAD["End of speech<br/>WebRTC VAD"]
    end
    subgraph Cloud["Model service you configure"]
        ASR["Speech → text"] --> LLM["Vision chat model"]
        LLM --> TTS["Text → speech"]
    end
    VAD --> ASR
    ROI --> LLM
    TTS --> SPK["🔊 Spoken hint"]
    LLM --> UI["💬 Answer with KaTeX"]
```

Capture and inference run in a separate native process of the same Rust binary, so a camera or driver hiccup never freezes the window. The cloud side is pluggable: DeepSeek works out of the box, and any OpenAI-compatible chat / transcription / speech endpoint (including one on `localhost`) can be used instead.

## 📦 Installation

**macOS (Apple Silicon)**

1. Download the latest **`StudyPal_x.y.z_aarch64.dmg`** from [Releases](https://github.com/zjmdong/studypal/releases/latest).
2. Open the DMG and drag **StudyPal** into **Applications**. Because the app uses an ad-hoc signature without Apple notarization, see [macOS installation](docs/user-guide.md#macos-installation) for first-launch steps and permissions.

**Windows x64**

1. Download the latest **`StudyPal_x.y.z_x64-setup.exe`** from [Releases](https://github.com/zjmdong/studypal/releases/latest).
2. Run it. The installer asks for administrator rights and installs to `%ProgramFiles%\StudyPal` for all users. It bundles the capture runtime and all offline models; WebView2 is downloaded automatically if it's missing.
3. Open **Settings → API** and enter your API key (or set the `DEEPSEEK_API_KEY` user environment variable), then click **Save**.
4. Click the camera icon in the input box and start studying.

> [!NOTE]
> The installer isn't code-signed, so Windows SmartScreen may show *“Windows protected your PC”*. Click **More info → Run anyway**. You can verify the download against the SHA-256 published with each release. In-app updates are checked against StudyPal's update signature before they install.

> [!TIP]
> On 0.1.10 or earlier, manually download and install [0.1.11](https://github.com/zjmdong/studypal/releases/tag/v0.1.11) once. StudyPal then checks for future updates automatically. You can also use **Settings → Software updates → Check for updates**. If you use 0.1.0 or 0.1.1, uninstall the old version first and keep your app data.

**Requirements:** Windows 10/11 (x64) · macOS 13+ (Apple Silicon) · a webcam (a 1080p USB camera like the Logitech C920 works well) · a microphone · speakers · an API key for a supported model service.

See the [user guide](docs/user-guide.md) for wake-word training, gesture control, service configuration and troubleshooting.

## 🛠️ Build from source

```powershell
git clone https://github.com/zjmdong/studypal.git
cd studypal
.\setup.ps1          # fetch & verify models, build a trimmed OpenCV, build the app
.\start.cmd          # run the debug build
.\setup.ps1 -Package # build the NSIS installer into target\release\bundle\nsis\
```

You'll need the Rust MSVC toolchain, Visual Studio 2022 C++ Build Tools with the Windows SDK, CMake, LLVM/Clang 19+, Git and Node.js with pnpm. Full details, the vision workbench and the regression suite are in the [development guide](docs/development.md).

## 🗂️ Project layout

```text
src/                 Rust backend (Tauri commands, conversations, credentials)
src/sensors/         Native capture process: camera, audio, vision, hands, wake words
crates/harness/      Modular harness: context, model client, tools, speech, storage
frontend/            WebView UI (vanilla JS + Material Web), no build step
richtext/            Source for the bundled Markdown/KaTeX/Material vendor files
tests/               End-to-end regression suite driving the real app
licenses/            Notices for bundled third-party components and models
setup.ps1            One-stop build, test and packaging script
```

## 🗺️ Roadmap

- [x] Text and image/PDF tutoring with rendered math
- [x] Live paper tracking with fingertip pointing and dwell-to-ask
- [x] Offline bilingual wake words and custom wake-word calibration
- [x] Configurable chat / ASR / TTS endpoints, with presets for DeepSeek, Zhipu, SiliconFlow, Bailian and Doubao speech
- [x] In-app updates with signature verification and two download sources
- [x] macOS support (Apple Silicon)
- [x] Self-trained page edge detection model, with automatic orientation however the paper lies or the camera is mounted
- [x] Camera resolution choice, enhanced page images and page-metered exposure
- [x] Editable tutor profiles: hints, finding mistakes, answers, teaching and review
- [x] Rich-text replies with headings, highlights and tables, and a stop button
- [x] Natural spoken formulas for maths, physics and chemistry, and long answers spoken to the end
- [x] Privacy-safe diagnostic log export
- [x] Modular harness, with existing features running on it as tools and capabilities
- [x] Local database for conversations and their context
- [ ] Continuous handwritten derivations across several lines
- [ ] Mistake review and memory across study sessions
- [ ] Real-time emotion and focus recognition
- [ ] Study statistics: time spent, focus over the session and mood curves, so students can see their own effort
- [ ] More languages and subjects

Have an idea? [Open a feature request](https://github.com/zjmdong/studypal/issues/new/choose).

## 🤝 Contributing

Contributions of all kinds are welcome — bug reports, docs, translations and code. Read the [contributing guide](CONTRIBUTING.md) to get started, and please report security issues privately as described in [SECURITY.md](SECURITY.md).

## 🙏 Acknowledgements

StudyPal stands on the shoulders of [Tauri](https://tauri.app/), [OpenCV](https://opencv.org/) and [OpenCV Zoo](https://github.com/opencv/opencv_zoo) (MediaPipe hand models), [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx), [ONNX Runtime](https://onnxruntime.ai/), [PaddlePaddle PP-LCNet](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx) (page orientation), the [SmartDoc 2015](https://github.com/jchazalon/smartdoc15-ch1-dataset) photos and [Poly Haven](https://polyhaven.com) textures our page model was trained on, [KaTeX](https://katex.org/), [markdown-it](https://github.com/markdown-it/markdown-it), [Material Web](https://github.com/material-components/material-web) and [Bricolage Grotesque](https://github.com/ateliertriay/bricolage). Full notices are in [`licenses/`](licenses/SOURCES.txt).

## ⭐ Star history

<a href="https://star-history.com/#zjmdong/studypal&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date&theme=dark">
    <img alt="Star history chart" src="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date" width="600">
  </picture>
</a>

## 📄 License

StudyPal is released under the [Apache License 2.0](LICENSE). Bundled third-party components keep their own licenses; see [`licenses/`](licenses/SOURCES.txt) and [`frontend/vendor/LICENSES.txt`](frontend/vendor/LICENSES.txt).

<div align="center">
<sub>Made for students who learn best with a pencil in hand. ✏️</sub>
</div>
