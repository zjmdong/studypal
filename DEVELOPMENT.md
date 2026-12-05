# StudyPal 桌面开发

## 在 Windows x64 上运行

从仓库根目录构建。需要 Rust MSVC 工具链、Visual Studio 2022 C++ Build Tools、Windows SDK、CMake、LLVM/Clang 19 或以上、Git 和 WebView2。让 `cmake.exe`、`clang.exe` 和 `cargo.exe` 可从 PowerShell 调用。生成安装包还需要 pnpm。

```powershell
.\setup.ps1
.\start.cmd
```

首次准备会核验模型的 SHA-256，构建精简的 OpenCV，再编译 Rust 程序。模型和本地编译缓存放在 `local-data/`。Windows 安装版已附带推理引擎、离线权重和所需运行库。

摄像头、麦克风和图像识别在同一份 Rust 程序的独立进程中运行。Media Foundation 负责摄像头，WASAPI 负责麦克风。纸面轮廓、可见边缘跟踪、透视映射、单指回退和 ROI 裁切使用 OpenCV。YOLO、手掌和 21 点手部模型与双语关键词模型共用 ONNX Runtime。WebRTC VAD 判断句尾，Windows.Data.Pdf 将 PDF 转成题图。

默认唤醒词是「小派」和「Hey Pal」。横装 C920 的默认纸面旋转为 90°，可以通过 `STUDYPAL_CAMERA_ROTATION` 选择 0、90、180 或 270。查看五个视觉处理阶段、导出 ROI 或测试两秒抓拍，请打开[视觉实验台](tools/cv_lab/README.md)。

## 服务配置

设置页可以分别填写对话、ASR 和 TTS 的地址、模型与密钥。选择「保存设置」后，Windows 凭据管理器按服务和来源地址保存密钥。远端使用 HTTPS，本地兼容服务支持 HTTP。官方 DeepSeek 也可以从当前用户的 `DEEPSEEK_API_KEY`、项目根目录的 `.env.local` 或 `API_KEY.txt` 读取。要让安装版使用已有的项目密钥文件，可以将该文件的绝对路径写入 `%APPDATA%\com.studypal.tutor\deepseek-key-path.txt`。

## 构建安装包

```powershell
.\setup.ps1 -Package
```

NSIS 安装包生成于 `target/release/bundle/nsis/`。构建脚本按清单收集运行所需 DLL、模型与许可说明，并使用 LZMA 压缩。首次安装到缺少 WebView2 的电脑时，安装程序会下载微软的引导程序。独立的 Release 可执行文件及其运行资源可用 `.\setup.ps1 -Release` 生成。

## 回归测试

```powershell
.\setup.ps1 -Test -Fixtures
node tests/replay.mjs
node tests/smoke.mjs settings
node tests/smoke.mjs workspace
node tests/smoke.mjs lab
node tests/smoke.mjs fps
node tests/smoke.mjs devices
```

`-Fixtures` 使用 Windows 已安装的中英文语音生成 WAV，并用 Rust 生成带指尖的 MJPEG 试卷录像。`replay` 检查双语唤醒、句尾、整页和指尖 ROI。`workspace` 使用本地兼容服务验证 PDF、文字/语音问答、历史记录、设备开关与取消操作。`settings` 使用独立 WebView2 档案验证下拉框文本、配置持久化和密钥掩码/查看。`fps` 和 `devices` 使用测试台的真实设备，请串行执行。设置 `STUDYPAL_TEST_EXE` 可对安装后的程序运行同一套产品回归。

`node tests/smoke.mjs zh`、`en` 和 `follow` 会实际调用配置的 DeepSeek 服务。`hardware` 会通过音箱播放问题并使用本机麦克风及摄像头，按使用量计费。
