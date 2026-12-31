<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-reverse.svg">
  <img src="assets/logo-primary.svg" alt="StudyPal" height="72">
</picture>

### 指着那一步，开口问，就讲这一步。

会看纸面的无感多模态 AI 学习伙伴，陪你在纸上做题。

[![Release](https://img.shields.io/github/v/release/zjmdong/studypal?style=flat-square&color=398BFF&label=release)](https://github.com/zjmdong/studypal/releases/latest)
[![License](https://img.shields.io/badge/license-Apache%202.0-2ea44f?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64%20%C2%B7%20macOS%20arm64-0078D4?style=flat-square)](#-安装)
[![Stars](https://img.shields.io/github/stars/zjmdong/studypal?style=flat-square&color=f5c518&logo=github&cacheSeconds=3600)](https://github.com/zjmdong/studypal/stargazers)

[![Rust](https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![SwiftUI](https://img.shields.io/badge/SwiftUI-F05138?style=flat-square&logo=swift&logoColor=white)](https://developer.apple.com/swiftui/)
[![WinUI 3](https://img.shields.io/badge/WinUI%203-0078D4?style=flat-square)](https://learn.microsoft.com/windows/apps/winui/winui3/)
[![OpenCV](https://img.shields.io/badge/OpenCV-5C3EE8?style=flat-square&logo=opencv&logoColor=white)](https://opencv.org/)
[![ONNX Runtime](https://img.shields.io/badge/ONNX%20Runtime-005CED?style=flat-square&logo=onnx&logoColor=white)](https://onnxruntime.ai/)

[English](README.md) · **简体中文**

[下载](https://github.com/zjmdong/studypal/releases/latest) · [使用文档](docs/user-guide.zh-CN.md) · [开发说明](docs/development.zh-CN.md) · [贡献指南](CONTRIBUTING.zh-CN.md) · [反馈问题](https://github.com/zjmdong/studypal/issues/new/choose)

<br>

<!-- Keep "www." and <picture>: without them GitHub swaps the link for an embedded player and takes over clicks on the GIF. -->
<a href="https://www.github.com/user-attachments/assets/f51adcd4-fe8f-47f3-91a3-a2ef76e1bdbe"><picture><img src="docs/assets/promo-zh.gif" alt="StudyPal 宣传片精华，点击观看完整视频" width="880"></picture></a>

<a href="https://www.github.com/user-attachments/assets/f51adcd4-fe8f-47f3-91a3-a2ef76e1bdbe"><b>▶ 观看完整视频（57 秒，有声）</b></a>

</div>

<br>

## ✨ 为什么做 StudyPal？

大多数 AI 作业工具要你把整道题打出来，或者拍下整页再等一份完整解答。StudyPal 更像坐在你旁边的老师：**你继续在纸上写，卡在哪一行就指着它问。** 它看得到你指着什么、听得到你的问题，然后用一句简短的语音提示讲*这一步*，而不是把整道题做完。用得越久，它越记得你容易卡在哪里、喜欢怎么学。

<table>
<tr>
<td width="50%" valign="top">

### ☝️ 在真实的纸上指着问
摄像头找到纸张、校正透视并跟踪指尖。食指在一处停留 1.5 秒，进度圈变绿，就可以直接开口。

</td>
<td width="50%" valign="top">

### 🎙️ 免手动的语音交互
说 **「小派」** 或 **「Hey Pal」** 唤醒，也可以录五遍训练自己的唤醒词。唤醒词检测和句尾判断都在本机离线运行。

</td>
</tr>
<tr>
<td valign="top">

### 🧠 记得你
小派会记下你容易卡住的地方、已经掌握的内容、喜欢的学习方式、目标和近期考试，以后讲题时用上。说一句「请记住……」，它会告诉你记下了什么。所有内容都在 **记忆** 页，可以置顶、修改、删除或导出。

</td>
<td valign="top">

### 🧩 模块化 harness 底座
每个问题都由自研的 Rust harness 处理：上下文、工具、记忆和模型客户端各自是独立模块。长对话会自动整理，可以一直聊下去；思考和每一步工具调用都会实时显示。

</td>
</tr>
<tr>
<td valign="top">

### 🧮 公式看得清，也听得懂
回答用 KaTeX 渲染公式；语音播报会像老师一样读出分式、导数和各类公式。

</td>
<td valign="top">

### 🧑‍🏫 给提示，不直接抄答案
默认老师设定只提示下一步思路；手指落在两行之间时，会先问一句具体的澄清问题。遇到难题，可以调高思考强度。

</td>
</tr>
<tr>
<td valign="top">

### 📎 整本 PDF、照片和项目
把题目照片或整本 PDF 讲义拖进来，小派只读需要的那几页。对话可以按项目归类，图片、PDF 和学习时拍的画面都能在 **文件** 页找到。

</td>
<td valign="top">

### 🔐 隐私优先
摄像头和麦克风数据在本机处理。对话、文件和记忆存在本地数据库里，记忆检索也在本机完成。只有回答问题所需的内容（问题、相关的局部画面和上下文）会发送到模型服务。

</td>
</tr>
</table>

## 📸 截图

<table>
<tr>
<td width="50%"><img src="docs/assets/live-zh.png" alt="macOS 上的实时辅导：纸面画面、指尖进度圈和回答"></td>
<td width="50%"><img src="docs/assets/chat-zh.png" alt="macOS 上的对话：侧边栏里的项目、思考过程、读取 PDF 页面和带公式的回答"></td>
</tr>
<tr>
<td align="center"><sub>macOS · 实时辅导：纸面、指尖和回答并排显示</sub></td>
<td align="center"><sub>macOS · 先显示思考和工具步骤，再给出带公式的回答</sub></td>
</tr>
<tr>
<td><img src="docs/assets/memory-zh.png" alt="macOS 上的记忆页：置顶、分类和统计"></td>
<td><img src="docs/assets/windows-zh.png" alt="Windows 上的对话：侧边栏里的项目和带公式的回答"></td>
</tr>
<tr>
<td align="center"><sub>macOS · 记忆页：小派记住的事，都可以修改</sub></td>
<td align="center"><sub>Windows · 按项目整理对话，回答带公式</sub></td>
</tr>
</table>

## 🧠 工作原理

```mermaid
flowchart LR
    subgraph Sense["你的电脑（离线）"]
        CAM["📷 摄像头"] --> DOC["纸面检测<br/>ONNX + OpenCV"]
        DOC --> HAND["指尖跟踪<br/>MediaPipe 手部模型"]
        MIC["🎙️ 麦克风"] --> KWS["唤醒词<br/>sherpa-onnx"]
        KWS --> VAD["句尾判断<br/>WebRTC VAD"]
    end
    subgraph Harness["StudyPal harness（Rust，在你的电脑上）"]
        CTX["上下文<br/>规则、记忆、对话、纸面"] --> LOOP["Agent 循环"]
        LOOP --> TOOLS["工具<br/>读 PDF、翻看对话、记忆、朗读"]
        TOOLS --> LOOP
        MEM["本地数据库<br/>对话、文件、记忆"] --> CTX
        TOOLS --> MEM
        LOOP -->|每轮结束后更新记忆| MEM
    end
    subgraph Cloud["模型服务"]
        ASR["语音转文字"]
        LLM["视觉对话模型<br/>可开启思考"]
        TTS["文字转语音"]
    end
    VAD --> ASR
    ASR --> CTX
    HAND --> CTX
    LOOP --> LLM
    LLM --> LOOP
    LOOP --> TTS
    TTS --> SPK["🔊 语音提示"]
    LOOP --> UI["💬 带公式的回答"]
```

每个问题都经过 harness。它先在模型的容量内组好上下文：辅导规则、你的记忆、之前的问答（最早的部分会整理成摘要）、纸面和这次的问题；再带着工具运行模型，把回答同时送到屏幕和扬声器。每轮结束后，它在后台更新记忆。记忆检索同时用关键词和本机向量（multilingual E5），学生的文字不会为此离开电脑。

采集和推理运行在同一个程序的独立子进程中，摄像头或驱动出问题时不会卡住窗口。

## 📦 安装

**macOS（Apple Silicon）**

1. 从 [Releases](https://github.com/zjmdong/studypal/releases/latest) 下载最新的 **`StudyPal_x.y.z_aarch64.dmg`**。
2. 打开 DMG，将 **StudyPal** 拖入「应用程序」。应用采用 ad-hoc 签名且未经过 Apple 公证，首次打开与权限设置见 [macOS 安装](docs/user-guide.zh-CN.md#macos-安装)。

**Windows x64**

1. 从 [Releases](https://github.com/zjmdong/studypal/releases/latest) 下载最新的 **`StudyPal_x.y.z_x64-setup.exe`**。
2. 双击运行。安装程序会请求管理员权限，默认安装到 `%ProgramFiles%\StudyPal`，供本机所有用户使用。安装包已包含采集运行时和全部离线模型。
3. 打开 **设置 → API 配置**，填写 API Key（或设置 Windows 用户环境变量 `DEEPSEEK_API_KEY`），设置会自动保存。
4. 点击输入框里的摄像头图标，开始学习。

> [!NOTE]
> 安装包没有进行代码签名，Windows SmartScreen 可能提示「Windows 已保护你的电脑」。点击 **更多信息 → 仍要运行** 即可。每个版本都附有 SHA-256，可用于校验下载文件。应用内更新下载的安装包会先校验 StudyPal 的更新签名，通过后才会安装。

> [!TIP]
> 使用 0.1.10 或更早版本，请先手动下载安装一次 [0.1.11](https://github.com/zjmdong/studypal/releases/tag/v0.1.11)。此后 StudyPal 会自动检查新版本，也可打开 **设置 → 软件更新 → 检查更新**。仍使用 0.1.0 或 0.1.1 的用户，请先卸载旧版，并保留应用数据。

**运行要求：** Windows 10/11 (x64) · macOS 13+ (Apple Silicon) · 摄像头（Logitech C920 这类 1080p USB 摄像头效果很好）· 麦克风 · 音箱 · 一个受支持的模型服务 API Key。

唤醒词训练、手势开关、服务配置和常见问题请看[使用文档](docs/user-guide.zh-CN.md)。

## 🛠️ 从源码构建

```sh
git clone https://github.com/zjmdong/studypal.git
cd studypal
```

**macOS**（Xcode 26 或以上、Rust、CMake、Ninja）

```sh
bash setup.sh             # 只需一次：下载并校验模型，编译精简版 OpenCV
bash macos-app/build.sh   # 编译应用并输出路径
```

**Windows**（带 WinUI、.NET 和 C++ 工作负载的 Visual Studio 2026、Rust、LLVM/Clang 19 或以上、Python 3）

```powershell
.\setup.ps1                    # 只需一次：下载并校验模型，编译精简版 OpenCV
.\windows-app\build.ps1 run    # 编译并启动应用
```

测试、打包和发布见[开发说明](docs/development.zh-CN.md)。

## 🗂️ 目录结构

```text
src/                 Rust 后端：对话、实时学习、凭据、更新
src/sensors/         采集进程：摄像头、音频、视觉、手部、唤醒词
crates/harness/      模块化 harness 底座：上下文、模型调用、工具、记忆、语音、存储
crates/host/         后端与界面之间的命令和事件
crates/updater/      带签名的更新
macos-app/           Mac 界面（SwiftUI）
windows-app/         Windows 界面（WinUI 3、C#）和安装程序
assets/、icons/      两个界面共用的图片、字体和图标
licenses/            随附第三方组件和模型的许可声明
```

## 🗺️ 路线图

- [x] 文字、照片和 PDF 答疑
- [x] 实时纸面跟踪，指着就能问
- [x] 离线中英双语和自定义唤醒词
- [x] 可配置的对话和语音服务
- [x] 带签名验证的应用内更新
- [x] 支持 Apple Silicon 的 macOS
- [x] 自训练纸面检测，自动摆正
- [x] 摄像头分辨率、画面增强和曝光
- [x] 可编辑的导师配置
- [x] 富文本回答，随时停止
- [x] 数理化公式自然朗读
- [x] 不含隐私的诊断日志导出
- [x] 模块化 Rust harness
- [x] 本地数据库存储对话和文件
- [x] 项目、文件页和上下文用量
- [x] 长对话自动整理
- [x] 思考模式，工具步骤可见
- [x] 按需读取整本 PDF
- [x] 长期记忆和记忆页
- [x] macOS 和 Windows 原生界面
- [ ] 跨多行的连续手写推导
- [ ] 跨次学习的错题回顾
- [ ] 实时情绪和专注度识别
- [ ] 学习时长和专注度统计
- [ ] 更多语言和学科

有想法？欢迎[提交功能建议](https://github.com/zjmdong/studypal/issues/new/choose)。

## 🤝 参与贡献

欢迎任何形式的贡献：反馈问题、改进文档、翻译和代码。请先阅读[贡献指南](CONTRIBUTING.zh-CN.md)；安全问题请按 [SECURITY.md](SECURITY.md) 私下报告。

## 🙏 致谢

StudyPal 基于这些优秀的项目：[OpenCV](https://opencv.org/) 与 [OpenCV Zoo](https://github.com/opencv/opencv_zoo)（MediaPipe 手部模型）、[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx)、[ONNX Runtime](https://onnxruntime.ai/)、[PaddlePaddle PP-LCNet](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx)（纸面方向）、训练纸面模型所用的 [SmartDoc 2015](https://github.com/jchazalon/smartdoc15-ch1-dataset) 照片和 [Poly Haven](https://polyhaven.com) 纹理、[KaTeX](https://katex.org/)、[markdown-it](https://github.com/markdown-it/markdown-it)、[RaTeX](https://github.com/erweixin/RaTeX)、[Tauri](https://tauri.app/) 的更新器和安装程序，以及 [Bricolage Grotesque](https://github.com/ateliertriay/bricolage)。完整声明见 [`licenses/`](licenses/SOURCES.txt)。

## ⭐ Star 趋势

<a href="https://star-history.com/#zjmdong/studypal&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date&theme=dark">
    <img alt="Star 趋势图" src="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date" width="600">
  </picture>
</a>

## 📄 许可证

StudyPal 以 [Apache License 2.0](LICENSE) 开源。随附的第三方组件保留各自的许可证，详见 [`licenses/`](licenses/SOURCES.txt)。

<div align="center">
<sub>献给习惯拿着笔学习的每一位同学。✏️</sub>
</div>
