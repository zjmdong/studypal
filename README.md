<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-reverse.svg">
  <img src="assets/logo-primary.svg" alt="StudyPal" height="72">
</picture>

### Point at the step. Ask out loud. Get a hint for *that* step.

A nonintrusive multi-modal AI tutor that looks at the paper you are working on.

[![Release](https://img.shields.io/github/v/release/zjmdong/studypal?style=flat-square&color=398BFF&label=release)](https://github.com/zjmdong/studypal/releases/latest)
[![License](https://img.shields.io/badge/license-Apache%202.0-2ea44f?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64%20%C2%B7%20macOS%20arm64-0078D4?style=flat-square)](#-installation)
[![Stars](https://img.shields.io/github/stars/zjmdong/studypal?style=flat-square&color=f5c518&logo=github&cacheSeconds=3600)](https://github.com/zjmdong/studypal/stargazers)

[![Rust](https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![SwiftUI](https://img.shields.io/badge/SwiftUI-F05138?style=flat-square&logo=swift&logoColor=white)](https://developer.apple.com/swiftui/)
[![WinUI 3](https://img.shields.io/badge/WinUI%203-0078D4?style=flat-square)](https://learn.microsoft.com/windows/apps/winui/winui3/)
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

Most AI homework helpers want you to type the whole problem or photograph the page and wait for a full solution. StudyPal works the way a tutor sitting next to you does: **you keep writing on paper, point at the line you're stuck on, and ask.** It sees what your finger is on, hears the question, and replies with a short spoken hint about *that* step — not the whole answer. Over time it remembers where you get stuck and how you like to learn.

<table>
<tr>
<td width="50%" valign="top">

### ☝️ Point-and-ask on real paper
A webcam finds the sheet, flattens its perspective and tracks your fingertip. Hold a finger on a spot for 1.5 s, the ring turns green, and you can just talk.

</td>
<td width="50%" valign="top">

### 🎙️ Hands-free voice
Say **“小派”** or **“Hey Pal”** — or train your own wake word with five recordings. Wake-word detection and end-of-speech detection run offline on your computer.

</td>
</tr>
<tr>
<td valign="top">

### 🧠 Remembers you
Pal notes where you get stuck, what you're good at, how you like to learn, your goals and coming tests, and uses them in later lessons. Say *“remember…”* and it tells you what it saved. Everything is on the **Memory** board, where you can pin, edit, delete or export it.

</td>
<td valign="top">

### 🧩 Built on a modular harness
A Rust harness of its own runs every question: context, tools, memory and the model client are separate modules. Long chats tidy themselves up so they can go on, and each thinking and tool step is shown as it runs.

</td>
</tr>
<tr>
<td valign="top">

### 🧮 Math that reads well — and sounds right
Answers render with KaTeX, and the speech engine reads fractions, derivatives and formulas the way a teacher would say them.

</td>
<td valign="top">

### 🧑‍🏫 Hints, not answer dumps
The default tutor nudges the next step and asks one clarifying question when your finger lands between two lines. For a hard question, turn up the thinking level.

</td>
</tr>
<tr>
<td valign="top">

### 📎 Whole PDFs, photos and projects
Drop in a photo or a whole PDF handout; Pal reads just the pages it needs. Group chats into projects, and find every image, PDF and desk photo on the **Files** board.

</td>
<td valign="top">

### 🔐 Private by design
Camera and microphone are processed on your computer. Conversations, files and memory live in a local database, and memory search runs locally too. Only what a question needs, such as the question, the relevant crops and the context, is sent to the model service.

</td>
</tr>
</table>

## 📸 Screenshots

<table>
<tr>
<td width="50%"><img src="docs/assets/live-en.png" alt="Live tutoring on macOS: paper view with fingertip ring and answer"></td>
<td width="50%"><img src="docs/assets/chat-en.png" alt="A chat on macOS: projects in the sidebar, a thinking step, a PDF page being read and an answer with rendered math"></td>
</tr>
<tr>
<td align="center"><sub>macOS · Live tutoring: the paper, your fingertip and the answer side by side</sub></td>
<td align="center"><sub>macOS · Thinking and tool steps, then an answer with rendered math</sub></td>
</tr>
<tr>
<td><img src="docs/assets/memory-en.png" alt="The Memory page on macOS with pinned notes, groups and statistics"></td>
<td><img src="docs/assets/windows-en.png" alt="The start page on Windows"></td>
</tr>
<tr>
<td align="center"><sub>macOS · The Memory page: what Pal knows about you, all editable</sub></td>
<td align="center"><sub>Windows · The start page</sub></td>
</tr>
</table>

## 🧠 How it works

```mermaid
flowchart LR
    subgraph Sense["Your computer (offline)"]
        CAM["📷 Webcam"] --> DOC["Paper detection<br/>ONNX + OpenCV"]
        DOC --> HAND["Fingertip tracking<br/>MediaPipe hands"]
        MIC["🎙️ Microphone"] --> KWS["Wake word<br/>sherpa-onnx"]
        KWS --> VAD["End of speech<br/>WebRTC VAD"]
    end
    subgraph Harness["StudyPal harness (Rust, on your computer)"]
        CTX["Context<br/>rules, memory, chat, page"] --> LOOP["Agent loop"]
        LOOP --> TOOLS["Tools<br/>read PDF, look back, memory, read aloud"]
        TOOLS --> LOOP
        MEM["Local database<br/>chats, files, memory"] --> CTX
        TOOLS --> MEM
        LOOP -->|learns after each turn| MEM
    end
    subgraph Cloud["Model service"]
        ASR["Speech → text"]
        LLM["Vision chat model<br/>with thinking"]
        TTS["Text → speech"]
    end
    VAD --> ASR
    ASR --> CTX
    HAND --> CTX
    LOOP --> LLM
    LLM --> LOOP
    LOOP --> TTS
    TTS --> SPK["🔊 Spoken hint"]
    LOOP --> UI["💬 Answer with KaTeX"]
```

Every question goes through the harness. It builds the context within the model's budget: the tutoring rules, your memory, earlier turns (or a summary of the oldest), the page and the question. Then it runs the model with its tools and streams the answer to the screen and the speaker. After each turn it updates memory in the background. Memory search mixes keywords with on-device vectors (multilingual E5), so no student text leaves your computer for it.

Capture and inference run in a separate process of the same program, so a camera or driver hiccup never freezes the window.

## 📦 Installation

**macOS (Apple Silicon)**

1. Download the latest **`StudyPal_x.y.z_aarch64.dmg`** from [Releases](https://github.com/zjmdong/studypal/releases/latest).
2. Open the DMG and drag **StudyPal** into **Applications**. Because the app uses an ad-hoc signature without Apple notarization, see [macOS installation](docs/user-guide.md#macos-installation) for first-launch steps and permissions.

**Windows x64**

1. Download the latest **`StudyPal_x.y.z_x64-setup.exe`** from [Releases](https://github.com/zjmdong/studypal/releases/latest).
2. Run it. The installer asks for administrator rights and installs to `%ProgramFiles%\StudyPal` for all users. It bundles the capture runtime and all offline models.
3. Open **Settings → API services** and enter your API key (or set the `DEEPSEEK_API_KEY` user environment variable). Settings save themselves.
4. Click the camera icon in the input box and start studying.

> [!NOTE]
> The installer isn't code-signed, so Windows SmartScreen may show *“Windows protected your PC”*. Click **More info → Run anyway**. You can verify the download against the SHA-256 published with each release. In-app updates are checked against StudyPal's update signature before they install.

> [!TIP]
> On 0.1.10 or earlier, manually download and install [0.1.11](https://github.com/zjmdong/studypal/releases/tag/v0.1.11) once. StudyPal then checks for future updates automatically. You can also use **Settings → Software updates → Check for updates**. If you use 0.1.0 or 0.1.1, uninstall the old version first and keep your app data.

**Requirements:** Windows 10/11 (x64) · macOS 13+ (Apple Silicon) · a webcam (a 1080p USB camera like the Logitech C920 works well) · a microphone · speakers · an API key for a supported model service.

See the [user guide](docs/user-guide.md) for wake-word training, gesture control, service configuration and troubleshooting.

## 🛠️ Build from source

```sh
git clone https://github.com/zjmdong/studypal.git
cd studypal
```

**macOS** (Xcode 26+, Rust, CMake, Ninja)

```sh
bash setup.sh             # once: fetch and verify models, build a trimmed OpenCV
bash macos-app/build.sh   # build the app and print its path
```

**Windows** (Visual Studio 2026 with the WinUI, .NET and C++ workloads, Rust, LLVM/Clang 19+, Python 3)

```powershell
.\setup.ps1                    # once: fetch and verify models, build a trimmed OpenCV
.\windows-app\build.ps1 run    # build and start the app
```

Tests, packaging and releasing are in the [development guide](docs/development.md).

## 🗂️ Project layout

```text
src/                 Rust backend: conversations, live sessions, credentials, updates
src/sensors/         Capture process: camera, audio, vision, hands, wake words
crates/harness/      Modular harness: context, model client, tools, memory, speech, storage
crates/host/         Commands and events between the backend and the interfaces
crates/updater/      Signed updates
macos-app/           Mac interface (SwiftUI)
windows-app/         Windows interface (WinUI 3, C#) and setup program
assets/, icons/      Pictures, typeface and icons both interfaces share
licenses/            Notices for bundled third-party components and models
```

## 🗺️ Roadmap

- [x] Text, photo and PDF tutoring
- [x] Live paper tracking with point-to-ask
- [x] Offline bilingual and custom wake words
- [x] Configurable chat and speech services
- [x] Signed in-app updates with two sources
- [x] macOS support on Apple Silicon
- [x] Self-trained page detection and auto-orientation
- [x] Camera resolution, enhancement and exposure options
- [x] Editable tutor profiles
- [x] Rich-text answers with a stop button
- [x] Natural spoken maths, physics and chemistry
- [x] Privacy-safe diagnostic log export
- [x] Modular Rust harness
- [x] Local database for chats and files
- [x] Projects, Files board and context meter
- [x] Long chats with automatic tidying up
- [x] Thinking mode with visible tool steps
- [x] Reading whole PDFs on demand
- [x] Long-term memory with a Memory board
- [x] Native interfaces for macOS and Windows
- [ ] Continuous handwritten derivations across lines
- [ ] Mistake review across study sessions
- [ ] Real-time emotion and focus recognition
- [ ] Study time and focus statistics
- [ ] More languages and subjects

Have an idea? [Open a feature request](https://github.com/zjmdong/studypal/issues/new/choose).

## 🤝 Contributing

Contributions of all kinds are welcome — bug reports, docs, translations and code. Read the [contributing guide](CONTRIBUTING.md) to get started, and please report security issues privately as described in [SECURITY.md](SECURITY.md).

## 🙏 Acknowledgements

StudyPal stands on the shoulders of [OpenCV](https://opencv.org/) and [OpenCV Zoo](https://github.com/opencv/opencv_zoo) (MediaPipe hand models), [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx), [ONNX Runtime](https://onnxruntime.ai/), [PaddlePaddle PP-LCNet](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx) (page orientation), the [SmartDoc 2015](https://github.com/jchazalon/smartdoc15-ch1-dataset) photos and [Poly Haven](https://polyhaven.com) textures our page model was trained on, [KaTeX](https://katex.org/), [markdown-it](https://github.com/markdown-it/markdown-it), [RaTeX](https://github.com/erweixin/RaTeX), the updater and setup program of [Tauri](https://tauri.app/), and [Bricolage Grotesque](https://github.com/ateliertriay/bricolage). Full notices are in [`licenses/`](licenses/SOURCES.txt).

## ⭐ Star history

<a href="https://star-history.com/#zjmdong/studypal&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date&theme=dark">
    <img alt="Star history chart" src="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date" width="600">
  </picture>
</a>

## 📄 License

StudyPal is released under the [Apache License 2.0](LICENSE). Bundled third-party components keep their own licenses; see [`licenses/`](licenses/SOURCES.txt).

<div align="center">
<sub>Made for students who learn best with a pencil in hand. ✏️</sub>
</div>
