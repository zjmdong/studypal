# Security Policy · 安全策略

**English** · [简体中文](#简体中文)

## Supported versions

Only the latest release receives security fixes. Please upgrade before reporting.

| Version | Supported |
| --- | --- |
| Latest release | ✅ |
| Older releases | ❌ |

## Reporting a vulnerability

**Please do not open a public issue for security problems.**

Report privately through GitHub: go to the repository's **Security** tab and click **[Report a vulnerability](https://github.com/zjmdong/studypal/security/advisories/new)**. Include:

- the affected version and Windows version;
- a description of the issue and its impact;
- steps or a proof of concept to reproduce it;
- any suggested fix.

We aim to acknowledge reports within **3 business days** and to share a fix plan within **14 days**. We'll credit you in the release notes unless you'd rather stay anonymous.

## Scope

In scope:

- leaking API keys or stored credentials;
- sending camera, microphone or conversation data anywhere other than the services the user configured;
- code execution through attachments (images, PDFs), model responses or the WebView;
- bypassing the Content Security Policy or Tauri capability restrictions;
- tampering with downloaded models or the installer.

Out of scope: vulnerabilities in third-party model providers, issues that require an already compromised PC or administrator access, and missing code signing on current installers (a known limitation).

## How StudyPal protects your data

- API keys are stored in **Windows Credential Manager**, scoped per service and per server origin, so a key is only ever sent to the server it was saved for.
- Remote services must use **HTTPS**; plain HTTP is only allowed for loopback addresses. Service URLs may not contain credentials, query strings or fragments.
- Release builds never read key files from disk. The `.env.local` / `API_KEY.txt` fallback exists only in debug builds and both files are git-ignored.
- The capture process is started with `DEEPSEEK_API_KEY` removed from its environment.
- The WebView runs under a strict CSP (`default-src 'self'`, no remote scripts, frames or connections) with a minimal Tauri capability set.
- Models and OpenCV sources downloaded by `setup.ps1` are pinned to exact versions and verified by SHA-256.

---

## 简体中文

### 支持的版本

只有最新版本会收到安全修复，报告前请先升级到最新版。

### 报告漏洞

**请不要通过公开 Issue 报告安全问题。**

请通过 GitHub 私下报告：进入仓库的 **Security** 页签，点击 **[Report a vulnerability](https://github.com/zjmdong/studypal/security/advisories/new)**，并写明：

- 受影响的 StudyPal 版本和 Windows 版本；
- 问题描述及其影响；
- 复现步骤或概念验证；
- 如有，建议的修复方式。

我们会在 **3 个工作日内** 确认收到，并在 **14 天内** 告知修复计划。除非你希望匿名，我们会在发布说明中致谢。

### 范围

属于范围内：

- 泄露 API Key 或已保存的凭据；
- 把摄像头、麦克风或对话数据发送到用户配置之外的地方；
- 通过附件（图片、PDF）、模型回复或 WebView 执行代码；
- 绕过内容安全策略或 Tauri 权限限制；
- 篡改下载的模型或安装包。

不属于范围内：第三方模型服务商自身的漏洞、需要电脑已被入侵或需要管理员权限才能利用的问题，以及当前安装包未签名（已知限制）。

### StudyPal 如何保护你的数据

- API Key 保存在 **Windows 凭据管理器** 中，按服务和服务器来源区分，密钥只会发送给保存时对应的服务器。
- 远程服务必须使用 **HTTPS**，只有本机回环地址允许 HTTP；服务地址中不能包含凭据、查询参数或片段。
- Release 构建不会从磁盘读取密钥文件。`.env.local` / `API_KEY.txt` 只在 Debug 构建中读取，且两者都已被 Git 忽略。
- 采集子进程启动时会移除环境变量 `DEEPSEEK_API_KEY`。
- WebView 运行在严格的 CSP 下（`default-src 'self'`，不允许远程脚本、框架或连接），并且只授予最少的 Tauri 权限。
- `setup.ps1` 下载的模型和 OpenCV 源码都固定到具体版本，并用 SHA-256 校验。
