# Third-party notices

- **codex-cockpit** (MIT), the direct upstream this project was derived from, and **Quota Float** (MIT), its foundation: the upstream MIT notice is retained in [LICENSE](../LICENSE). https://github.com/HouSiyuan2001/codex-cockpit · https://github.com/silverlion2/quota-float
- **SQLite**, compiled into the app via `rusqlite` (`bundled`), public domain. https://sqlite.org/copyright.html
- **zstd**, via the `zstd` crate, BSD-3-Clause. https://github.com/facebook/zstd
- React, Tauri and the other locked dependencies keep their own licenses; see `package-lock.json` and `src-tauri/Cargo.lock` for resolved versions.

The provider names and logos in `src/assets/logos/` (Codex, Claude, Antigravity, DeepSeek) belong to their owners and are used only to identify the supported tools. This project is not affiliated with or endorsed by OpenAI, Anthropic, Google or DeepSeek.

## Quota and local usage integrations

- [wb-token-meter](https://github.com/FightZhanAng/wb-token-meter/blob/39eb48d0b739fcb39c75922cfea6863e2c173c92/src/shared/collector.ts) — WorkBuddy usage fields and parent/subagent layout adapted to the local Rust ledger. No session titles, credit database or login integration.
- [CodexBar](https://github.com/steipete/CodexBar/blob/4fe80b9893462a85ea3a472f76afdcba2d913a27/Sources/CodexBarCore/UsagePace.swift) — linear quota pace and reset boundary adapted to TypeScript, with additional freshness checks.
- [CC Switch](https://github.com/farion1231/cc-switch/blob/ad2d7333df5dfe07dca2bcb8bdeb0ec2e17b5be2/docs/user-manual/zh/4-proxy/4.4-usage.md) — input-based cache hit metric. No proxy or request log integration.

The following MIT terms apply to the respective projects above.

```text
MIT License

Copyright (c) 2026 FightZhanAng
Copyright (c) 2026 Peter Steinberger
Copyright (c) 2025 Jason Young

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
