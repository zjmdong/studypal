<!-- Please open pull requests against the `dev` branch. · 请向 `dev` 分支提交 PR。 -->

## What does this change? · 改动内容

<!-- Link the issue if there is one: Closes #123 -->

## How was it tested? · 如何测试

- [ ] `cargo fmt --check` and `cargo clippy --locked`
- [ ] `.\setup.ps1 -Test`
- [ ] `cargo test -p studypal-harness` (if the harness changed · 修改了 harness 时)
- [ ] Relevant `node tests/smoke.mjs …` suites · 相关的回归测试
- [ ] Tried it in the app · 在应用中实际验证

## Checklist · 检查清单

- [ ] UI strings have both Chinese and English · 界面文字已提供中英文
- [ ] Docs updated if behaviour or setup changed · 行为或安装有变化时已更新文档
- [ ] No keys, personal data or recordings included · 未包含密钥、个人信息或录音录像
- [ ] No server addresses, keys, prices or other private service details · 本 PR 不含服务器地址、密钥、价格等私有信息
- [ ] Screenshots attached for UI changes · 界面改动已附截图
