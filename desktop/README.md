# StudyPal Windows 技术验证版

点击「开始学习」，把试卷放到 C920 下，指着一行说「小派，这一步怎么来的？」。英文默认唤醒词是 **Hey Pal**。开始前可以更改两个唤醒词。播报结束后有七秒可以直接追问，再次说唤醒词或点「直接提问」可以打断当前回答。「结束学习」释放采集设备。

界面显示实时桌面、当轮实际发送的整页和局部、学生的完整转写、老师的字幕，以及句尾判定、首句字幕和预计起声耗时。手离开后仍会从本次提问附近的短时缓存取指向图。摄像头只找到纸面时发送整页。输入框的加号可附上图片、1–6 页 PDF 或 TXT、Markdown、CSV 文本。上传文件与本轮纸面可同时发送，点击消息附件可查看，删除对话会一并清理本机附件。

## 在 Windows 启动

需要 64 位 Python 3.11、Rust MSVC 工具链、Visual Studio C++ Build Tools 和 WebView2 Runtime。项目根目录的 `API_KEY.txt` 可放单行 DeepSeek API Key，也可设置 `DEEPSEEK_API_KEY`。开发密钥文件和测试素材由 Git 忽略。

从仓库根目录运行：

```powershell
.\desktop\setup.ps1
.\desktop\start.cmd
```

首次准备会安装本地依赖并校验下载的 YOLO 和双语唤醒模型。安装好后，双击 `desktop\start.cmd` 即可。默认给横装 C920 的纸面顺时针旋转 90°，可在启动前设置 `STUDYPAL_CAMERA_ROTATION` 为 0、90、180 或 270。这是从源码运行的 Windows 开发版。Windows x64 安装版的发布步骤见下文。

## 构建 Windows x64 安装包

运行上述开发环境初始化步骤后，在仓库根目录执行下列命令。构建电脑需安装 pnpm，首次打包会下载 Tauri CLI、Python 嵌入式发行包及 Windows 安装工具。

```powershell
.\.venv\Scripts\python.exe desktop/package_windows.py
```

生成的 NSIS 安装程序位于 `desktop/target/release/bundle/nsis/`。它为当前 Windows 用户安装，内置本地采集和 PDF 运行时。云端密钥由使用者配置。

## 一轮提问

| 模块 | 实现 |
| --- | --- |
| 桌面与会话 | Tauri 2、Rust 和 WebView2。Rust 管理本地采集进程、轮次、话题历史、请求取消和云端连接。 |
| 本地感知 | Python 子进程复用 CV 实验台的 OpenCV、YOLO、MediaPipe 和单指回退检测。Sherpa-ONNX 双语关键词模型在本机等候唤醒，WebRTC VAD 检测句尾，音频和选帧使用同一单调时钟。 |
| 语音识别 | 本轮 PCM16 WAV 发送给 DeepSeek ASR，界面显示服务实际返回的文字。 |
| 看题及辅导 | DeepSeek V4.1 Flash 的官方模型名为 `deepseek-flash`。Rust 通过 SSE 按完整短句接收字幕和口播稿，并保留同页最近五轮已完成的问答。 |
| 公式与播报 | 输入框预览和双方消息使用本机 Markdown、KaTeX 和 mhchem 排版公式。Rust 在送入 DeepSeek TTS 前处理课堂读法，包括 sin 方 2x、D V over D T。每句独立合成，返回的 24 kHz PCM 直接进入 Web Audio 播放队列。 |

模型接收本轮问题、随消息提交的材料和相关历史，追问时可回看最近一次带附件的问题。连续摄像头与麦克风流在本机处理。从源码运行时需要保留仓库及其虚拟环境。

官方协议见 [语音识别](https://api-docs.deepseek.com/zh-cn/guides/asr/)、[图像理解](https://api-docs.deepseek.com/zh-cn/guides/vision/) 和 [语音合成](https://api-docs.deepseek.com/zh-cn/guides/tts/)。

## 分项测试与整链路测试

在仓库根目录运行。生成测试语音需要安装中文及 en-US 的 Windows 桌面语音，自动操作 WebView 的测试使用 Node 22 或更高版本。用 PowerShell 7 运行中文语音素材脚本。

```powershell
.\desktop\tests\fixtures.ps1
.\.venv\Scripts\python -m unittest discover -s tools/cv_lab
.\.venv\Scripts\python -m unittest discover -s desktop/tests
cargo test --locked --manifest-path desktop/Cargo.toml
cargo test --locked --manifest-path desktop/Cargo.toml live_derivative_roundtrip -- --ignored --nocapture
cargo build --locked --manifest-path desktop/Cargo.toml
node desktop/tests/smoke.mjs zh
node desktop/tests/smoke.mjs en
node desktop/tests/smoke.mjs follow
node desktop/tests/smoke.mjs hardware
```

前三种桌面回放打开真实 Tauri 窗口，输入自动生成的试卷、模拟手指和语音，检查唤醒、图像配对、真实 DeepSeek 接口、字幕、音频播放结束和停止会话。追问测试还检查第二句话在自然停顿后仍被完整识别，并要求模型给出所问步骤的结果。

`hardware` 通过真实音箱播放测试问题，经真实麦克风唤醒，发送摄像头当时看到的纸面。实机没有手指时，图像只包含整页。请串行运行有声测试，避免音箱的其他声音进入正在测的麦克风。四种桌面测试和导数回听测试均会实际调用 DeepSeek，产生按用量计费的请求。

界面的「预计起声」从本地检测到的最后一个有声帧算起，包括句尾等待、云端处理、PCM 传输和 Web Audio 的播放排期。精确的物理扬声器起声延迟需要外部回录测量。

## 聊天首页与服务设置

Windows 主窗口从 `desktop/frontend/` 加载。首页可直接输入问题，摄像头与麦克风只在进入实时学习后开启。侧边栏保存本机对话。实时页的文字和语音都可结合当轮纸面及指尖局部图；设备可以分别开关或从设置更换。

在「设置 → 对话」中可以新建并切换辅导配置，每个配置保存一份系统提示词。学习偏好由所有配置共用，展开即可查看实际发送的完整提示词。语音页可改唤醒词、试听实际 TTS 音色，以及设置播放速度、语调和音量。DeepSeek 提供 `stella` 和 `tide`。兼容服务可输入其支持的音色标识。在学习期间保存服务配置或唤醒词会重新建立采集会话。

三个服务默认使用官方 DeepSeek 地址。自定义 Base URL 填至 API 前缀，例如 `https://example.com/v1`。远程服务使用 HTTPS，本机测试服务可使用 HTTP。手动填写的密钥仅在本次打开期间保留；环境变量和项目密钥文件只用于 DeepSeek 官方地址。「测试连接」会向当前选中的服务发送一次实际请求。

| 自定义服务 | 需要支持的协议 |
| --- | --- |
| 对话 | `POST /chat/completions`，流式 SSE、JSON 对象输出。纸面辅导还需要支持多张 `image_url` 图片。 |
| ASR | `POST /audio/transcriptions`，multipart 文件与模型名，响应含 `text`。 |
| TTS | `POST /audio/speech`，支持模型名、音色及 `response_format=pcm`，返回 24 kHz 单声道 PCM16。 |

运行 `node desktop/tests/smoke.mjs workspace` 可用本机兼容服务验证设置、历史、取消请求、设备开关和实时文字选图。`text` 模式验证真实 DeepSeek 文字答疑。`devices` 模式使用测试台的 C920 和 USB2.0 FHD 摄像头验证原生设备切换，测试后切回 C920。测试使用独立的 WebView 数据目录。
