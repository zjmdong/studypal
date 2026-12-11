# 参与贡献 StudyPal

[English](CONTRIBUTING.md) · **简体中文**

感谢你帮助改进 StudyPal！问题反馈、文档修正、翻译、测试素材和代码都非常欢迎。

参与本项目即表示你同意遵守我们的[行为准则](CODE_OF_CONDUCT.md)。

## 参与方式

- **反馈问题**：使用[问题反馈表单](https://github.com/zjmdong/studypal/issues/new/choose)，写明 Windows 版本、StudyPal 版本、摄像头和麦克风型号以及具体复现步骤。
- **建议功能**：提交功能建议，并说明它能帮助哪种学习场景。
- **改进文档**：错别字修正和更清楚的说明都很有价值。请尽量同步更新中英文版本，或在 PR 中注明哪一版还需要更新。
- **编写代码**：可以从标记为 `good first issue` 或 `help wanted` 的 Issue 开始；较大的改动请先开 Issue 讨论方案。

> [!IMPORTANT]
> 请勿在 Issue 或 PR 中附上 API Key、`.env.local`、真实学生的录音录像或其他个人信息。安全问题请私下报告，详见 [SECURITY.md](SECURITY.md)。

## 开发环境

按照[开发说明](docs/development.zh-CN.md)安装工具链，用 `.\setup.ps1` 构建，用 `.\start.cmd` 运行。

## 分支

- `main`：稳定分支，只包含已发布的版本。
- `dev`：日常开发分支。**请向 `dev` 提交 Pull Request。**

## Pull Request 检查清单

1. Fork 仓库，从 `dev` 创建分支，例如 `fix/wake-word-timeout`。
2. 每个 PR 只做一件事，重构和行为变更请分开提交。
3. 确认可以构建，且相关检查通过：
   ```powershell
   cargo fmt --all --check
   cargo clippy --locked
   cargo test --locked -p studypal-harness
   .\setup.ps1 -Test
   node tests/smoke.mjs settings   # 以及与你的改动相关的测试
   ```
4. 界面改动请附截图（如涉及，请同时提供浅色和深色），并提供中英文文字（`frontend/locale.js`）。
5. 不要在前端引入远程资源，内容安全策略（CSP）只允许本地文件。
6. 行为或安装步骤有变化时，请同步更新文档。
7. 填写 Pull Request 模板。

## 提交信息

我们遵循 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/)：

```text
feat(voice): guide hands-free wake word enrollment
fix(ui): show a slashed hand when gesture wake is off
docs: explain camera rotation
```

常用类型：`feat`、`fix`、`perf`、`refactor`、`test`、`docs`、`build`、`chore`。标题使用祈使语气，长度控制在 72 个字符左右。

## 第三方代码和模型

新增依赖、模型或素材时，请确认其许可证与 Apache-2.0 兼容，并把许可声明加入 `licenses/`（原生依赖和模型）或 `frontend/vendor/LICENSES.txt`（前端）。下载地址请固定到具体版本和 SHA-256，与 `setup.ps1` 的做法一致。

## 许可证

提交贡献即表示你同意你的贡献以 [Apache License 2.0](LICENSE) 授权。
