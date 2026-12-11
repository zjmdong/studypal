<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="frontend/assets/logo-reverse.svg">
  <img src="frontend/assets/logo-primary.svg" alt="StudyPal" height="72">
</picture>

### 指着那一步，开口问，就讲这一步。

会看纸面的无感多模态 AI 学习伙伴，陪你在纸上做题。

[![Release](https://img.shields.io/github/v/release/zjmdong/studypal?style=flat-square&color=398BFF&label=release)](https://github.com/zjmdong/studypal/releases/latest)
[![License](https://img.shields.io/badge/license-Apache%202.0-2ea44f?style=flat-square)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64%20%C2%B7%20macOS%20arm64-0078D4?style=flat-square)](#-安装)
[![Stars](https://img.shields.io/github/stars/zjmdong/studypal?style=flat-square&color=f5c518&logo=github&cacheSeconds=3600)](https://github.com/zjmdong/studypal/stargazers)

[![Rust](https://img.shields.io/badge/Rust-000000?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Tauri](https://img.shields.io/badge/Tauri%202-24C8DB?style=flat-square&logo=tauri&logoColor=white)](https://tauri.app/)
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

大多数 AI 作业工具要你把整道题打出来，或者拍下整页再等一份完整解答。StudyPal 更像坐在你旁边的老师：**你继续在纸上写，卡在哪一行就指着它问。** 它看得到你指着什么、听得到你的问题，然后用一句简短的语音提示讲*这一步*，而不是把整道题做完。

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

### 🧮 公式看得清，也听得懂
回答用 KaTeX 渲染公式；语音播报会像老师一样读出分式、导数和各类公式。

</td>
<td valign="top">

### 🧑‍🏫 给提示，不直接抄答案
默认老师设定只提示下一步思路；手指落在两行之间时，会先问一句具体的澄清问题。

</td>
</tr>
<tr>
<td valign="top">

### 📎 也支持照片和 PDF
没有摄像头？把题目照片或 PDF 试卷拖进来，用文字提问。PDF 的每一页都会转成老师能看的图片。

</td>
<td valign="top">

### 🔐 本地优先，密钥自己掌握
摄像头和麦克风数据在本机处理，只有问题和相关的局部画面会发送到*你自己配置*的模型服务。密钥保存在 Windows 凭据管理器或 macOS 钥匙串中。

</td>
</tr>
</table>

## 📸 截图

<table>
<tr>
<td><img src="docs/assets/live-tutoring.png" alt="实时辅导：纸面画面、指尖进度圈和回答"></td>
<td><img src="docs/assets/chat.png" alt="附带题图的文字问答和公式渲染"></td>
</tr>
<tr>
<td align="center"><sub>实时辅导：纸面、指尖和回答并排显示</sub></td>
<td align="center"><sub>针对照片或 PDF 提问，公式用 KaTeX 渲染</sub></td>
</tr>
<tr>
<td><img src="docs/assets/bilingual.png" alt="首页，一半中文一半英文"></td>
<td><img src="docs/assets/settings.png" alt="设置窗口"></td>
</tr>
<tr>
<td align="center"><sub>整个界面可在中文和英文之间切换</sub></td>
<td align="center"><sub>设置语言、设备、外观、语音和 API 服务</sub></td>
</tr>
</table>

## 🧠 工作原理

```mermaid
flowchart LR
    subgraph PC["你的电脑（离线）"]
        CAM["📷 摄像头<br/>Media Foundation / AVFoundation"] --> DOC["纸面检测<br/>ONNX + OpenCV"]
        DOC --> HAND["指尖跟踪<br/>MediaPipe 手部模型"]
        HAND --> ROI["整页 + 指尖局部图"]
        MIC["🎙️ 麦克风<br/>WASAPI"] --> KWS["唤醒词<br/>sherpa-onnx"]
        KWS --> VAD["句尾判断<br/>WebRTC VAD"]
    end
    subgraph Cloud["你配置的模型服务"]
        ASR["语音转文字"] --> LLM["视觉对话模型"]
        LLM --> TTS["文字转语音"]
    end
    VAD --> ASR
    ROI --> LLM
    TTS --> SPK["🔊 语音提示"]
    LLM --> UI["💬 带公式的回答"]
```

采集和推理运行在同一个 Rust 程序的独立子进程中，摄像头或驱动出问题时不会卡住窗口。云端部分可替换：默认支持 DeepSeek，也可以改用任何 OpenAI 兼容的对话、转写和语音合成接口（包括本机 `localhost` 上的服务）。

## 📦 安装

**macOS（Apple Silicon）**

1. 从 [Releases](https://github.com/zjmdong/studypal/releases/latest) 下载最新的 **`StudyPal_x.y.z_aarch64.dmg`**。
2. 打开 DMG，将 **StudyPal** 拖入「应用程序」。应用采用 ad-hoc 签名且未经过 Apple 公证，首次打开与权限设置见 [macOS 安装](docs/user-guide.zh-CN.md#macos-安装)。

**Windows x64**

1. 从 [Releases](https://github.com/zjmdong/studypal/releases/latest) 下载最新的 **`StudyPal_x.y.z_x64-setup.exe`**。
2. 双击运行。安装程序会请求管理员权限，默认安装到 `%ProgramFiles%\StudyPal`，供本机所有用户使用。安装包已包含采集运行时和全部离线模型；缺少 WebView2 时会自动联网补装。
3. 打开 **设置 → API 配置**，填写 API Key（或设置 Windows 用户环境变量 `DEEPSEEK_API_KEY`），点击 **保存设置**。
4. 点击输入框里的摄像头图标，开始学习。

> [!NOTE]
> 安装包没有进行代码签名，Windows SmartScreen 可能提示「Windows 已保护你的电脑」。点击 **更多信息 → 仍要运行** 即可。每个版本都附有 SHA-256，可用于校验下载文件。应用内更新下载的安装包会先校验 StudyPal 的更新签名，通过后才会安装。

> [!TIP]
> 使用 0.1.10 或更早版本，请先手动下载安装一次 [0.1.11](https://github.com/zjmdong/studypal/releases/tag/v0.1.11)。此后 StudyPal 会自动检查新版本，也可打开 **设置 → 软件更新 → 检查更新**。仍使用 0.1.0 或 0.1.1 的用户，请先卸载旧版，并保留应用数据。

**运行要求：** Windows 10/11 (x64) · macOS 13+ (Apple Silicon) · 摄像头（Logitech C920 这类 1080p USB 摄像头效果很好）· 麦克风 · 音箱 · 一个受支持的模型服务 API Key。

唤醒词训练、手势开关、服务配置和常见问题请看[使用文档](docs/user-guide.zh-CN.md)。

## 🛠️ 从源码构建

```powershell
git clone https://github.com/zjmdong/studypal.git
cd studypal
.\setup.ps1          # 下载并校验模型、构建精简版 OpenCV、编译程序
.\start.cmd          # 运行 Debug 版本
.\setup.ps1 -Package # 生成 NSIS 安装包到 target\release\bundle\nsis\
```

需要 Rust MSVC 工具链、带 Windows SDK 的 Visual Studio 2022 C++ 生成工具、CMake、LLVM/Clang 19 或以上、Git，以及 Node.js 和 pnpm。完整步骤、视觉实验台和回归测试见[开发说明](docs/development.zh-CN.md)。

## 🗂️ 目录结构

```text
src/                 Rust 后端（Tauri 命令、对话管理、凭据管理）
src/sensors/         原生采集进程：摄像头、音频、视觉、手部、唤醒词
crates/harness/      模块化 harness 底座：上下文、模型调用、工具、语音、存储
frontend/            WebView 界面（原生 JS + Material Web，无需构建）
richtext/            打包 Markdown/KaTeX/Material 前端依赖的源码
tests/               驱动真实应用的端到端回归测试
licenses/            随附第三方组件和模型的许可声明
setup.ps1            一站式构建、测试和打包脚本
```

## 🗺️ 路线图

- [x] 文字、图片和 PDF 答疑，公式渲染
- [x] 实时纸面跟踪、指尖指向和停留提问
- [x] 离线中英双语唤醒词，自定义唤醒词校准
- [x] 可配置的对话、ASR、TTS 服务，内置 DeepSeek、智谱、硅基流动、百炼、豆包语音预设
- [x] 应用内更新、更新包签名验证和双下载源
- [x] 支持 macOS（Apple Silicon）
- [x] 使用自训练纸张边缘检测模型，无论纸张怎么放、摄像头怎么装都能自动摆正
- [x] 可选摄像头分辨率、纸面图像增强和按纸面自动曝光
- [x] 可编辑的导师配置：提示、找错、给答案、教学和复习
- [x] 富文本回答（标题、高亮、表格），回答中可随时停止
- [x] 数理化公式自然朗读，长回答完整读完
- [x] 不含隐私内容的诊断日志导出
- [x] 模块化 harness 底座，现有功能全面接入为工具和能力
- [x] 本地数据库，存储对话与上下文
- [ ] 跨多行的连续手写推导
- [ ] 错题回顾和跨次学习记忆
- [ ] 实时情绪和专注度识别
- [ ] 学习统计：学习时长、全程专注度和情绪曲线，让学生看见自己的努力
- [ ] 更多语言和学科

有想法？欢迎[提交功能建议](https://github.com/zjmdong/studypal/issues/new/choose)。

## 🤝 参与贡献

欢迎任何形式的贡献：反馈问题、改进文档、翻译和代码。请先阅读[贡献指南](CONTRIBUTING.zh-CN.md)；安全问题请按 [SECURITY.md](SECURITY.md) 私下报告。

## 🙏 致谢

StudyPal 基于这些优秀的项目：[Tauri](https://tauri.app/)、[OpenCV](https://opencv.org/) 与 [OpenCV Zoo](https://github.com/opencv/opencv_zoo)（MediaPipe 手部模型）、[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx)、[ONNX Runtime](https://onnxruntime.ai/)、[PaddlePaddle PP-LCNet](https://huggingface.co/PaddlePaddle/PP-LCNet_x1_0_doc_ori_onnx)（纸面方向）、训练纸面模型所用的 [SmartDoc 2015](https://github.com/jchazalon/smartdoc15-ch1-dataset) 照片和 [Poly Haven](https://polyhaven.com) 纹理、[KaTeX](https://katex.org/)、[markdown-it](https://github.com/markdown-it/markdown-it)、[Material Web](https://github.com/material-components/material-web) 和 [Bricolage Grotesque](https://github.com/ateliertriay/bricolage)。完整声明见 [`licenses/`](licenses/SOURCES.txt)。

## ⭐ Star 趋势

<a href="https://star-history.com/#zjmdong/studypal&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date&theme=dark">
    <img alt="Star 趋势图" src="https://api.star-history.com/svg?repos=zjmdong/studypal&type=Date" width="600">
  </picture>
</a>

## 📄 许可证

StudyPal 以 [Apache License 2.0](LICENSE) 开源。随附的第三方组件保留各自的许可证，详见 [`licenses/`](licenses/SOURCES.txt) 和 [`frontend/vendor/LICENSES.txt`](frontend/vendor/LICENSES.txt)。

<div align="center">
<sub>献给习惯拿着笔学习的每一位同学。✏️</sub>
</div>
