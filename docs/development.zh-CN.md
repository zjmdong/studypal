# 开发说明

[English](development.md) · **简体中文**

## 架构

StudyPal 是基于 [Tauri 2](https://tauri.app/) 的 Rust workspace，最终编译成单个程序：

| 部分 | 位置 | 说明 |
| --- | --- | --- |
| 窗口、命令 | `src/` | `chat.rs`（文字问答、PDF）、`session.rs`（实时学习）、`tutor_turn.rs`（通过 harness 处理每次提问）、`conversations.rs`（对话存储和导入）、`cloud.rs`（按设置创建模型服务）、`credentials.rs`（Windows 凭据管理器） |
| harness 底座 | `crates/harness/` | 上下文、模型调用、工具、语音识别与合成、公式朗读、SQLite 存储和提示词。纯 Rust，不依赖原生库，测试可以在任何平台运行 |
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
| `.\setup.ps1 -Test` | 编译并运行应用的 Rust 单元测试 |
| `cargo test -p studypal-harness` | 运行 harness 的测试，不需要模型和 OpenCV |
| `.\setup.ps1 -Fixtures` | 生成回放测试用的语音和视频素材 |

## 开发配置

- **API Key：** 设置 `DEEPSEEK_API_KEY`，或在 **设置 → API 配置** 中保存。Debug 构建还会读取仓库根目录 `.env.local` 中的 `DEEPSEEK_API_KEY=…` 或 `API_KEY.txt` 中的密钥。这两个文件已被 Git 忽略，且 Release 构建在编译时排除了这段读取逻辑。
- **摄像头旋转：** `STUDYPAL_CAMERA_ROTATION` 设为 `0`、`90`、`180` 或 `270` 时固定旋转角度，不设则自动转正。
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
node tests/smoke.mjs providers
node tests/smoke.mjs history
node tests/smoke.mjs lab
```

- `-Fixtures` 使用 Windows 已安装的中英文语音生成 WAV（需要 zh-CN 和 en-US 语音包），并生成带指尖的 MJPEG 试卷录像。
- `replay` 检查双语唤醒、句尾、整页和指尖 ROI。
- `workspace` 使用本地模拟服务验证 PDF、文字/语音问答、历史记录、设备开关和取消操作。
- `settings` 使用独立 WebView2 档案验证界面文字、配置持久化和密钥掩码。
- `history` 检查 0.2.0 对话的导入和数据库。
- 在 Debug 构建中，smoke 测试不会碰你自己的对话、日志和密钥：数据写入 `local-data/tutor-test/` 下的临时目录，密钥只放在内存中。
- 设置 `STUDYPAL_TEST_EXE` 可以测试另一个 **Debug** 构建。Release 构建不使用测试目录，对安装版运行会写入你真实的对话数据。

部分测试会使用真实硬件或付费接口，请逐个、按需运行：

| 测试 | 使用 |
| --- | --- |
| `fps`、`devices` | 真实摄像头和麦克风 |
| `zh`、`en`、`follow`、`text` | DeepSeek，密钥由 `DEEPSEEK_API_KEY` 提供（计费），不使用应用里保存的密钥 |
| `hardware` | 音箱、麦克风、摄像头和 DeepSeek，密钥由 `DEEPSEEK_API_KEY` 提供（计费） |

每个 PR 都会由 `checks.yml` 检查 harness 的格式、lint 和测试，并扫描是否误提交了密钥。

## 重建前端依赖包

`frontend/vendor/` 已提交到仓库，因此构建应用不需要 Node。需要更新时：

```powershell
cd richtext
pnpm install --frozen-lockfile
pnpm build
```

这会重新生成 `frontend/vendor/*` 和 `LICENSES.txt`，请连同锁文件一起提交。

## 发布流程

1. 在 `dev` 上同步修改 `Cargo.toml` 和 `Cargo.lock` 的版本，更新 `CHANGELOG.md`，在 `docs/releases/vX.Y.Z.md` 编写中英文更新说明，再把 `dev` 合并到 `main`。
2. 在 **Actions → Release → Run workflow** 选择分支。勾选 `test_signing` 后，工作流会用内置公钥校验安装包，可在 Actions 产物里检查两份更新清单。普通手动构建和 `main` 构建只输出安装包与校验和。
3. 准备正式发布时推送对应的 `vX.Y.Z` 标签。工作流先向草稿上传安装包、分离签名、校验和及 GitHub 更新清单，再公开 Release。签名中的版本号必须与清单一致。在 Actions Secrets 中配置 `TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。本机运行 `.\setup.ps1 -Package` 时可不提供签名密钥。
4. 如需启用 R2 镜像，创建 bucket（建议名称 `studypal-downloads`），绑定公开域名 `dl-sp-cf.zjmdo.com`，并生成仅作用于该 bucket 的对象读写凭据。在仓库 Variables 中设置 `R2_ACCOUNT_ID`、`R2_BUCKET`，在 Secrets 中设置 `R2_ACCESS_KEY_ID`、`R2_SECRET_ACCESS_KEY`。标签发布会先将长期缓存的文件上传到 `studypal/vX.Y.Z/`，最后替换禁止缓存的 `studypal/latest.json`。镜像不可用时会在 Actions 中显示警告。手动运行工作流仅上传 Actions 产物。

R2 清单上传成功后，标签发布流程按主、次、补丁版本号保留最新的三个稳定版目录，并保留桶中 `studypal/latest.json` 实际指向的版本。回滚时可能保留四个稳定版。日志会列出保留、已删除和删除失败的目录。运行 `node --test tests/r2-retention.mjs` 可用模拟桶验证这些规则。

下载源统一在 `src/update_sources.json` 定义。在仓库根目录运行 `node scripts/update-manifests.mjs X.Y.Z <输出目录> <Windows安装包> <Mac更新包.app.tar.gz>` 可验证同目录的签名并生成双源清单。测试自动更新请在独立构建中使用一次性公钥，将 debug 客户端的 `STUDYPAL_UPDATE_ENDPOINT` 设为逗号分隔的两个本机清单地址。正式构建仅接受 HTTPS。

`main` 构建会更新共享的 Rust 缓存。`release.yml` 中的 `OPENCV_SDK_SHA256` 有值时，工作流下载并校验 `deps-opencv-4.12.0` 上的 SDK；留空时从源码编译 OpenCV。更改 OpenCV 版本或编译参数后，通过 [OpenCV SDK 工作流](../.github/workflows/opencv-sdk.yml) 刷新 SDK，并在配置中填入摘要里的 SHA-256。

要用真实服务检查 OpenCode Go 模型，请设置 `OPENCODE_GO_KEY` 和 `STUDYPAL_GO_MODELS=kimi-k3,glm-5.3`（要检查的模型，或 `all`），然后运行 `cargo test every_opencode_go_model -- --ignored --nocapture`。测试使用合成数据和隔离的数据库，覆盖普通问答、记忆工具、图片、各思考档位、PDF 阅读和对话整理。测试会消耗订阅额度：每个模型约 20 次请求，有些模型额度很少。请只检查需要的模型，例如新增的模型。各模型接受的参数写在 `crates/harness/src/llm/opencode.rs`，离线时使用的列表是同目录的 `opencode-models.json`。

双源端到端测试使用内置一次性公钥的 0.1.10 debug 客户端和与其匹配签名的 0.1.11-test NSIS 安装包。请在临时工作区构建这两个版本，将 `STUDYPAL_TEST_EXE` 指向 debug 客户端，`STUDYPAL_TEST_INSTALLER` 指向测试安装包。生成常规回放样本后运行 `node tests/smoke.mjs updates`，脚本会启动两个回环 HTTP 服务，通过真实 WebView 验证下载、签名和安装确认，在 Windows 请求提权前结束。测试后删除一次性密钥。

## 代码风格

- Rust：`cargo fmt --all` 和 `cargo clippy`。harness 须通过 `cargo clippy -p studypal-harness --all-targets -- -D warnings`。
- JavaScript/CSS：保持现有的原生 ES 风格，不新增运行时依赖或远程资源（CSP 会阻止）。
- 每个界面文字都需要中文原文，并在 `frontend/locale.js` 中添加英文翻译。

## Apple Silicon 构建

Release 工作流使用 GitHub 托管的 **macos-15 ARM64**、Xcode SDK、Rust、CMake、Ninja、Node 和 pnpm，部署目标为 macOS 13.0。原 macos-14 运行器已退役。在仓库根目录运行：

```sh
bash setup.sh --debug
bash setup.sh --test
bash setup.sh --release
bash setup.sh --package
```

脚本先校验模型与 sherpa-onnx 库，再准备 OpenCV 4.12.0。应用的动态库位于 `Contents/Frameworks`，模型和本地化权限说明位于 `Contents/Resources`。主窗口先申请权限，再以 `--sensors` 启动同一程序。AVFoundation 按设备唯一 ID 打开摄像头，CoreAudio 接入原有的 16 kHz 音频处理流程。PDFKit 渲染 PDF，登录钥匙串按服务与来源保存密钥。

Windows 和 macOS 两个任务并行构建。Mac 任务挂载 DMG，检查 ad-hoc 签名、架构、动态库、模型和权限说明，并在无摄像头环境下启动包内采集自检。签名预演还会用一次性密钥构建两个测试版本，验证损坏包被拒绝，再实际替换临时应用而不重启。最后一个任务验证两种签名及对应版本，生成各含两个平台的 GitHub、Cloudflare 清单。仅版本标签会正式发布，随后向 R2 传版本文件，最后替换清单并清理旧版本。

**合并后维护者操作**：手动运行 **OpenCV SDK**，选择 **platform = macos-arm64**，生成非 Latest 的预发布版本 `deps-opencv-4.12.0-macos-arm64`。将运行摘要中的 SHA-256 通过 PR 填入 `.github/workflows/release.yml` 的 `MACOS_SDK_SHA256`。该值为空时，CI 从固定的源码提交编译并缓存 SDK。
