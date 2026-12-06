# Security / 安全

## Reporting / 报告漏洞

Please report vulnerabilities privately through GitHub: **Security → Report a vulnerability** on this repository. Don't include real credentials, tokens or personal session logs in the report.

请通过本仓库的 **Security → Report a vulnerability** 私下报告，不要在报告里附真实的凭据、令牌或个人会话记录。

## Design / 设计边界

- No server, no account, no telemetry. Everything stays in the app's per-user data folder.
- Session logs of other tools are opened read-only in shared mode; only metadata (time, model, token counts, session id, working-folder name) is extracted. Conversation content and titles are never stored or displayed.
- Network access is limited to the items the user enables on first launch: Anthropic's usage endpoint with Claude Code's existing login, DeepSeek's balance endpoint with the user's key, Antigravity's local service, and GitHub for update checks.
- Credentials are used in memory only and never written to logs or the app's data. A pasted DeepSeek key is stored in the OS credential store (Windows Credential Manager / macOS Keychain).
- Update packages are verified with the public key in `src-tauri/tauri.conf.json`. Installers are not code-signed yet (see README).

## Before publishing / 发布前

Run `npm run audit:public -- --history`, `npm audit` and `cargo audit`, and review new images and commit authors by hand.
