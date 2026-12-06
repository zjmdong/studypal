# 开发说明

[English](development.md) · **简体中文**

## 架构

StudyPal 是基于 [Tauri 2](https://tauri.app/) 的单个 Rust 程序：

| 部分 | 位置 | 说明 |
| --- | --- | --- |
| 窗口、命令、云端客户端 | `src/` | `chat.rs`（文字问答、PDF）、`session.rs`（实时学习）、`cloud.rs`（对话/ASR/TTS 流式调用）、`credentials.rs`（Windows 凭据管理器）、`math_speech.rs`（公式朗读） |
| 采集进程 | `src/sensors/` | 同一程序以 `--sensors` 启动。Media Foundation 摄像头、WASAPI 麦克风、OpenCV 纸面跟踪、ONNX Runtime 手部模型、sherpa-onnx 唤醒词、WebRTC VAD，通过 stdin/stdout 的 JSON 行与主程序通信 |
| 界面 | `frontend/` | 由 Tauri 直接加载的原生 JavaScript 和 CSS，无需打包工具。严格 CSP，不加载任何远程资源 |
| 前端依赖包 | `richtext/` | 用 esbuild 生成 `frontend/vendor/`（markdown-it、KaTeX、Material Web） |
| 测试 | `tests/`、`src/sensors/tests.rs` | Node 脚本通过 DevTools 协议驱动真实 WebView2；Rust 单元测试覆盖解析、时序和视觉工具函数 |

## 环境要求（Windows x64）

- Rust stable MSVC 工具链（`rustup default stable-x86_64-pc-windows-msvc`）
- Visual Studio 2022 生成工具，勾选「使用 C++ 的桌面开发」和 Windows SDK
- CMake 3.24 或以上
- LLVM/Clang 19 或以上（`opencv` crate 生成绑定时需要）
- Git、`curl.exe` 和 `tar.exe`（Windows 10/11 自带）
- Microsoft Edge WebView2 运行时
- Node.js 20+ 和 pnpm：仅打包、回归测试和重建 `frontend/vendor` 时需要

请确保在 PowerShell 中可以直接调用 `cmake.exe`、`clang.exe` 和 `cargo.exe`，或把 `LIBCLANG_PATH` 设为 `libclang.dll` 所在目录。

## 构建和运行

```powershell
.\setup.ps1
.\start.cmd
```

首次运行时，`setup.ps1` 会：

1. 下载视觉和唤醒模型，并逐个核验 SHA-256；
2. 按固定提交克隆 OpenCV 4.12.0，构建精简的 `opencv_world` DLL；
3. 编译 Debug 程序，并把运行所需 DLL 复制到旁边。

模型和本地编译缓存放在 Git 忽略的 `local-data/` 中，之后只会重新构建有变化的部分。

| 命令 | 结果 |
| --- | --- |
| `.\setup.ps1` | Debug 版本，位于 `target\debug\` |
| `.\setup.ps1 -Release` | 可独立运行的 Release 目录 `target\release\`（含 DLL 和 `models\`） |
| `.\setup.ps1 -Package` | NSIS 安装包，位于 `target\release\bundle\nsis\` |
| `.\setup.ps1 -Test` | 编译并运行 Rust 单元测试 |
| `.\setup.ps1 -Fixtures` | 生成回放测试用的语音和视频素材 |

## 开发配置

- **API Key：** 设置 `DEEPSEEK_API_KEY`，或在 **设置 → API 配置** 中保存。Debug 构建还会读取仓库根目录 `.env.local` 中的 `DEEPSEEK_API_KEY=…` 或 `API_KEY.txt` 中的密钥。这两个文件已被 Git 忽略，且 Release 构建在编译时排除了这段读取逻辑。
- **摄像头旋转：** `STUDYPAL_CAMERA_ROTATION` 可设为 `0`、`90`（默认）、`180` 或 `270`。
- **测试输入：** `STUDYPAL_TEST_WAV`、`STUDYPAL_TEST_FOLLOW_WAV` 和 `STUDYPAL_TEST_VIDEO` 用录制文件代替麦克风和摄像头，供回归测试使用。

## 视觉实验台

```powershell
.\start.cmd --cv-lab
```

实验台与正式应用共用摄像头、纸面跟踪、手部推理和透视映射代码。在右上角选择摄像头。左侧始终显示原始画面、纸张轮廓和手部标记；上方五个页签分别显示拉平文档与边缘、手部与指尖、独立方形 ROI、整页准星和 ROI 边框，以及两秒自动抓拍。

抓拍仅在「自动抓拍」页启用，一次停留只拍一组。每组包含 `document.png`、`roi.png` 和 `coordinates.json`。Debug 构建保存到 `local-data/captures`，安装版保存到 `%LOCALAPPDATA%\com.studypal.tutor\captures`。

## 回归测试

```powershell
.\setup.ps1 -Test -Fixtures
node tests/replay.mjs
node tests/smoke.mjs settings
node tests/smoke.mjs workspace
node tests/smoke.mjs interface
node tests/smoke.mjs training
node tests/smoke.mjs lab
```

- `-Fixtures` 使用 Windows 已安装的中英文语音生成 WAV（需要 zh-CN 和 en-US 语音包），并生成带指尖的 MJPEG 试卷录像。
- `replay` 检查双语唤醒、句尾、整页和指尖 ROI。
- `workspace` 使用本地模拟服务验证 PDF、文字/语音问答、历史记录、设备开关和取消操作。
- `settings` 使用独立 WebView2 档案验证界面文字、配置持久化和密钥掩码。
- 设置 `STUDYPAL_TEST_EXE` 可对安装后的程序运行同一套检查。

部分测试会使用真实硬件或付费接口，请逐个、按需运行：

| 测试 | 使用 |
| --- | --- |
| `fps`、`devices` | 真实摄像头和麦克风 |
| `zh`、`en`、`follow`、`text` | 已配置的 DeepSeek 服务（计费） |
| `hardware` | 音箱、麦克风、摄像头和云端服务（计费） |

## 重建前端依赖包

`frontend/vendor/` 已提交到仓库，因此构建应用不需要 Node。需要更新时：

```powershell
cd richtext
pnpm install --frozen-lockfile
pnpm build
```

这会重新生成 `frontend/vendor/*` 和 `LICENSES.txt`，请连同锁文件一起提交。

## 发布流程

1. 修改 `Cargo.toml` 中的 `version`（运行 `cargo check` 同步 `Cargo.lock`）。
2. 提交到 `dev` 并验证，然后快进合并到 `main`。
3. 推送 `vX.Y.Z` 标签。[发布工作流](../.github/workflows/release.yml) 会在 Windows 运行器上构建安装包、计算 SHA-256 并发布 GitHub Release。

每次向 `main` 推送代码时，同一个工作流也会构建一次（不发布），让共享的 Rust 缓存保持最新，这样打标签后的构建约 15 分钟完成。工作流不再编译 OpenCV，而是下载预发布版本 `deps-opencv-4.12.0` 中预编译好的 SDK。修改 `setup.ps1` 里的 OpenCV 版本或编译参数后，需要手动运行 [OpenCV SDK 工作流](../.github/workflows/opencv-sdk.yml)，并把运行摘要里的 SHA-256 填到 `release.yml` 的 `OPENCV_SDK_SHA256`。

## 代码风格

- Rust：`cargo fmt` 和 `cargo clippy`。
- JavaScript/CSS：保持现有的原生 ES 风格，不新增运行时依赖或远程资源（CSP 会阻止）。
- 每个界面文字都需要中文原文，并在 `frontend/locale.js` 中添加英文翻译。
