# 开发说明

[English](development.md) · **简体中文**

## 架构

StudyPal 由一套 Rust 后端和各系统的原生界面组成。后端编译成库 `studypal_core`，界面通过 `src/lib.rs` 中的几个 C 函数调用命令、接收事件。

| 部分 | 位置 | 说明 |
| --- | --- | --- |
| 后端 | `src/` | `chat.rs`（文字问答、PDF）、`session.rs`（实时学习）、`tutor_turn.rs`（让每个问题经过 harness）、`conversations.rs`（对话存储和导入）、`cloud.rs`（把设置转成模型服务）、`credentials.rs`（Windows 凭据管理器、macOS 钥匙串）、`updates.rs` |
| Harness | `crates/harness/` | 上下文、模型调用、工具、语音识别与合成、公式朗读、SQLite 存储和提示词。纯 Rust，不依赖原生库，测试可在任何平台运行 |
| 采集进程 | `src/sensors/` | 同一个程序以 `--sensors` 启动：摄像头、麦克风、OpenCV 纸面跟踪、ONNX Runtime 手部模型、sherpa-onnx 唤醒词、WebRTC VAD，通过标准输入输出的 JSON 行与主程序通信 |
| 命令宿主、更新器 | `crates/host/`、`crates/host-macros/`、`crates/updater/` | 为后端提供命令、事件和路径，以及带签名的更新。命名和更新包格式沿用 0.4.0 之前所用的 Tauri，因此旧版可以直接更新 |
| Mac 应用 | `macos-app/` | SwiftUI，见其 [README](../macos-app/README.md) |
| Windows 应用 | `windows-app/` | WinUI 3 和 C#，提前编译为本机代码，见其 [README](../windows-app/README.md) |
| 共用图片 | `assets/`、`icons/` | 标志、示例题、字体，以及两个应用共用的图标（`icons/interface.txt`） |

## macOS（Apple Silicon）

需要 Xcode 26 或以上、Rust stable、CMake 和 Ninja。

```sh
bash setup.sh                  # 只需一次：模型、sherpa-onnx、静态 OpenCV
bash macos-app/build.sh        # 编译应用并输出路径
bash macos-app/build.sh test   # 后端测试和 Swift 测试
```

也可以打开 `macos-app/StudyPal.xcodeproj` 点击运行。最低支持 macOS 13.0。

## Windows x64

需要 Visual Studio 2026（*WinUI 应用程序开发*、*.NET 桌面开发*、*使用 C++ 的桌面开发* 三个工作负载）、Rust stable（MSVC 工具链）、LLVM/Clang 19 或以上、Git 和 Python 3。生成安装程序还需要 NSIS 3。

```powershell
.\setup.ps1                    # 只需一次：模型、sherpa-onnx、静态 OpenCV
.\windows-app\build.ps1 run    # 编译并启动应用
.\windows-app\build.ps1 test   # 后端、公式库和界面的测试
```

也可以打开 `windows-app\StudyPal.sln`，选择 `x64` 后按 F5。

两个准备脚本都会用 SHA-256 校验每个下载文件，并从固定的提交编译 OpenCV 4.12.0。所有内容放在 `local-data/`，不会进入 Git。

## 开发配置

- **独立数据：** 开发版使用另外的标识（`com.studypal.mac`、`com.studypal.windows`）、数据目录和凭据条目，不会影响已安装的正式版，也不检查更新。
- **API Key：** 设置 `DEEPSEEK_API_KEY`，或在 **设置 → API 配置** 中保存。调试版还会读取仓库根目录 `.env.local` 中的 `DEEPSEEK_API_KEY=…`，或只含密钥的 `API_KEY.txt`。两个文件都已被 Git 忽略，正式版不包含这段逻辑。
- **测试输入：** 调试版中，`STUDYPAL_TEST_DATA_DIR` 会把所有数据放到另一个目录，密钥只留在内存；`STUDYPAL_TEST_WAV`、`STUDYPAL_TEST_FOLLOW_WAV` 和 `STUDYPAL_TEST_VIDEO` 用录音和录像代替麦克风和摄像头。

## 测试

| 命令 | 范围 |
| --- | --- |
| `cargo test -p studypal-harness` | harness，不需要模型和原生库 |
| `macos-app/build.sh test`、`windows-app\build.ps1 test` | 后端和界面 |
| `macos-app/tour.sh <目录>`、`windows-app\build.ps1 tour <目录>` | 用临时数据和本机模拟服务走一遍应用，检查结果并保存截图 |
| `macos-app/update-test.sh <目录>` | 用一次性密钥测试损坏、不完整和取消的更新，再完成一次真实更新 |

标有 `#[ignore]` 的测试会调用收费服务或需要额外文件，请只在需要时逐个运行。例如检查 OpenCode Go 模型：设置 `OPENCODE_GO_KEY` 和 `STUDYPAL_GO_MODELS=kimi-k3,glm-5.3`（或 `all`），运行 `cargo test every_opencode_go_model -- --ignored --nocapture`。它使用合成数据和隔离的数据库，每个模型约消耗 20 次请求。各模型接受的参数写在 `crates/harness/src/llm/opencode.rs`，离线列表是同目录的 `opencode-models.json`。

每个 PR 都会由 `checks.yml` 检查全部 Rust 代码的格式、harness 的 lint 和测试，并扫描历史中是否有密钥。推送到 `dev` 和 `main` 时，`release.yml` 会编译并测试两个应用，安装包保留七天。

## Mac 上的 Markdown 和公式

`macos-app/richtext/dist` 已提交到仓库，因此编译应用不需要 Node。需要更新时：

```sh
cd macos-app/richtext
pnpm install --frozen-lockfile
pnpm build
```

请把生成的文件（含 `LICENSES.txt`）和锁文件一起提交。Windows 应用使用的是 `windows-app/richtext` 中的 Rust 库。

## 发布流程

1. 在 `dev` 上修改版本号：`Cargo.toml` 和 `Cargo.lock`、`windows-app/Directory.Build.props`、Xcode 工程的 `MARKETING_VERSION`，可用 `scripts/check-version.sh` 核对。更新 `CHANGELOG.md`，在 `docs/releases/vX.Y.Z.md` 编写中英文说明，再把 `dev` 合并到 `main`。
2. 预演发布：运行 **Actions → Release → Run workflow** 并勾选 `test_signing`。它会给两个安装包签名，用 `src/update_key.pub` 中的公钥校验，并生成两份更新清单作为产物，但不发布。其他构建不签名。
3. 正式发布：推送对应的 `vX.Y.Z` 标签。工作流先把安装包、签名、校验和与更新清单上传到草稿，再公开 Release。需要在 Actions Secrets 中配置 `TAURI_SIGNING_PRIVATE_KEY` 和 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`，签名格式沿用 Tauri。
4. R2 镜像是可选的。创建 bucket，绑定公开域名 `dl-sp-cf.zjmdo.com`，设置 Variables `R2_ACCOUNT_ID`、`R2_BUCKET` 和 Secrets `R2_ACCESS_KEY_ID`、`R2_SECRET_ACCESS_KEY`。标签发布会先把文件上传到 `studypal/vX.Y.Z/`，再替换 `studypal/latest.json`，最后保留最新的三个版本和清单指向的版本。镜像不可用时只显示警告。`node --test tests/r2-retention.mjs` 可验证这些规则。

下载源定义在 `src/update_sources.json`。要在本机生成清单，请运行 `node scripts/update-manifests.mjs X.Y.Z <输出目录> <Windows安装包> <Mac更新包.app.tar.gz>`，每个包旁边须有对应的 `.sig`。

不再随 Windows 安装包提供的文件，要加入 `windows-app/installer/installer.nsi` 的 `DeleteOldFiles`，否则会一直留在更新用户的电脑上。

## 代码风格

- Rust：运行 `cargo fmt --all`，`cargo clippy --workspace --all-targets` 不能有警告。`macos-app/build.sh cargo …` 会用 Mac 构建的设置运行 cargo。
- 界面文字都要有中文和英文：`macos-app/StudyPal/Localizable.xcstrings`；只有 Windows 才有的文字放在 `windows-app/Core/Strings/en.windows.json`。`build.ps1 strings` 会带入 Mac 应用的文字。
- 两个应用的图标都来自 `icons/interface.txt`，重建方法见各自的 README。
