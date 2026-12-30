# Security / 安全

## Reporting / 报告漏洞

Please use **Security → Report a vulnerability** on this repository to report an issue privately. Include the version, OS and steps using synthetic data. Leave out credentials, tokens, personal logs, account details and screenshots containing private data.

请通过本仓库的 **Security → Report a vulnerability** 私下报告漏洞。提供版本、系统和使用虚构数据的复现步骤即可。请勿附真实密钥、登录信息、会话记录或含私人信息的截图。

## Data and permissions / 数据与权限

- FullBar has no account service, telemetry or cloud sync. Settings and usage records stay on this computer. Other tools' usage logs are opened read-only. The ledger stores metadata such as timestamps, token counts, model names, session IDs and working folder names. It excludes conversation bodies and titles.
- Visibility and data access have separate controls. Hiding a tool leaves previously granted access in effect. Turn off its recording and quota permissions to stop those operations. Local tool detection is separate from permission to read usage.
- Codex, Grok Build and WorkBuddy usage comes from local records. Antigravity quota checks use its local service. Claude quota checks use the existing Claude Code login at `api.anthropic.com`. The Claude CLI handles sign-in and optional background renewal.
- DeepSeek balance checks use `api.deepseek.com`. A manually saved key goes into Windows Credential Manager or macOS Keychain. Reading a Harness key requires separate permission. An environment variable can also supply the key.
- ZCode and MiniMax Code each have a separate local usage permission. FullBar reads counts and task metadata from their local usage tables in read-only mode. A subscription key is unnecessary for these local reads. You can check a subscription with local usage access turned off.
- Manual subscription queries send the relevant key only to the selected provider, MiniMax (`api.minimax.cn`) or Zhipu (`open.bigmodel.cn`). These keys are held in memory and cleared independently on disconnect or when FullBar exits.
- Update checks contact GitHub. The app verifies downloaded updates with the public key configured in `src-tauri/tauri.conf.json`. This is separate from OS publisher signing.

隐藏平台后，原有读取授权仍然有效。要停止读取，请在设置中关闭对应的「记录」和「额度」。智谱 ZCode 和 MiniMax Code 各有本机用量读取开关，只读本机数据库中的用量与任务元数据。不开记录也可以单独查订阅。手动查询 MiniMax 和智谱订阅时，密钥只发送给对应服务，断开该项或退出程序后清除。手动保存的 DeepSeek 密钥存放在系统凭据管理器或钥匙串。各项数据来源和联网范围见 [README](README.md)。

## Before publishing / 发布前

Run `npm run audit:public`, `npm audit` and `cargo audit`. Review new images and commit authors manually. In a clone containing public history only, include `npm run audit:public -- --history`.
