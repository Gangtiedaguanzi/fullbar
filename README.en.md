<p align="center"><img src="docs/images/icon.png" width="108" alt=""></p>
<h1 align="center">FullBar · 满格</h1>
<p align="center">Created and maintained by <a href="https://github.com/Gangtiedaguanzi"><b>Gangtiedaguanzi</b></a></p>
<p align="center"><b>Battery bars for your AI</b><br>See how much quota you have left, when it resets and how many tokens you used today.</p>
<p align="center">Windows · macOS　｜　Local-first　｜　Free and open source</p>
<p align="center"><a href="https://github.com/Gangtiedaguanzi/fullbar/releases/latest"><b>Download the latest release</b></a>　·　<a href="#install">Install or update</a>　·　<a href="https://github.com/Gangtiedaguanzi/fullbar/releases">Release history</a>　·　<a href="README.md">中文</a></p>

<p align="center"><img src="docs/images/hero.jpg" width="840" alt="The desktop capsule and six-tool overview with Codex selected"><br><sub>The app interface is in Chinese. Screenshots use fictional data. Choose light, dark or system appearance.</sub></p>

## What's new in 0.2.0

Antigravity says you have 19% left. Is that for the next few hours or the entire week? Open its tab to see the Gemini and Claude/GPT pools and their respective reset windows.

- **Six tools in one view.** Grok Build and WorkBuddy join the overview. Select one tool for a closer look while keeping the others in sight.
- **Separate visibility and access.** Hide a tab while keeping its usage history up to date. To stop collection or quota checks, turn off the corresponding permission.
- **Track down usage.** Search for GLM or MiniMax across tasks. Only matching models count toward the filtered totals. Check two mainland China subscription plans separately in Settings.
- **A quieter desktop.** Fold or hide the capsule. Pin it separately from the panel. After the pointer leaves, the panel can close after one minute, five minutes or never. The Mac menu bar can show remaining quota.

## Install

**Already running 0.1.0?** Open Settings and click **检查** next to the version number. Choose **更新** when the update appears. On Mac, put FullBar in Applications first. You can also download an installer from [GitHub Releases](https://github.com/Gangtiedaguanzi/fullbar/releases/latest).

| System | File ending | How to install |
|---|---|---|
| Windows 10 / 11, x64 | `_x64-setup.exe` | Run the per-user installer. It can install WebView2 if needed. |
| macOS 11 or later, Apple silicon or Intel | `_universal.dmg` | Open the disk image, drag FullBar to Applications and launch it there. |

The installers have no Windows publisher or Apple Developer ID signature. Your OS may warn about the publisher. Verify the source and only install files you trust. In-app updates use a separate signature check. The updater handles `latest.json`, `.sig` and `.app.tar.gz` automatically.

<details>
<summary>Install or update with one command</summary>

The commands below download and run code from this repository. Review [install.ps1](install.ps1) or [install.sh](install.sh) first. Run the command in your own system terminal. An AI assistant's isolated shell may install the app in a temporary profile.

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.ps1 | iex
```

**macOS Terminal**

```sh
curl -fsSL https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.sh | sh
```

</details>

## Get started

On first launch, review the tools and permissions. Hover over a switch to see its data source. Review launch at login and update checks, then click **开始使用**. The first scan can take a while. When FullBar finds a new tool, you can save your choices or leave access off.

<p align="center"><img src="docs/images/capsule.jpg" width="620" alt="Six capsules showing remaining quota, balance or today's token count"></p>

Scroll on the capsule to change tools. Click the ring to switch between weekly and five-hour windows when both exist. Click the capsule to open the panel for usage, cache hit rates and estimated cost. Activity uses a grid for daily and cumulative views and bars for weekly totals.

<p align="center"><img src="docs/images/panel.jpg" width="900" alt="Grok Build and WorkBuddy usage in dark and light themes"></p>

Search tasks by project, tool, model or session ID. The right panel shows a GLM filter. Where the relationship is known, subagent usage rolls up into the parent task.

<p align="center"><img src="docs/images/tasks.jpg" width="900" alt="All tasks and tasks filtered to GLM models"></p>

## Data sources

| Tool | Local records | Quota or balance |
|---|---|---|
| Codex | Local usage and quota snapshots | Updated by local sessions. No separate network request. |
| Claude Code | Session usage | With permission, uses Claude Code's login at `api.anthropic.com`. |
| Antigravity | Usage and project folder names | Queries the running service on this computer. Shows available quota pools separately. |
| DeepSeek Harness | Session usage | With permission, checks your balance at `api.deepseek.com` with your API key. |
| Grok Build | Usage metadata in `usage.json` | Shows today's tokens. Local records don't supply a subscription percentage. |
| WorkBuddy | Tasks, subagents and cache hits | Shows today's tokens. Local records can't establish remaining quota or actual charges. |

**Optional manual plan checks.** Use a mainland China subscription key for MiniMax M Plan (`api.minimax.cn`) or Zhipu GLM Coding Plan (`open.bigmodel.cn`) in Settings. Refresh or disconnect each independently. The key stays in memory until you disconnect that plan or quit the app. Plan readings do not add tokens to task totals.

<p align="center"><img src="docs/images/settings.jpg" width="900" alt="Extended settings views showing display, logging and quota controls, plan checks and Mac menu bar options"></p>

## Privacy and permissions

- No FullBar account, telemetry or cloud sync. Settings and usage stay on the device. Enabled quota checks, sign-in and updates contact their respective services.
- FullBar opens usage records read-only. It extracts metadata such as time, model, token counts, session identifiers and working folder names. It does not store or display conversation text or titles.
- Claude Code handles sign-in and optional background renewal. FullBar does not save another copy of the login. macOS may prompt for Keychain access.
- A manually saved DeepSeek key goes into Windows Credential Manager or macOS Keychain. The app also supports `DEEPSEEK_API_KEY`. Reading the key saved by Harness requires separate permission.
- You can disable automatic checks and still check for updates manually. Report security concerns privately as described in [SECURITY.md](SECURITY.md).

## FAQ

**Why is an old quota marked 未同步?** The previous reading has not been confirmed. Restore the data source and refresh. Codex needs a new local record. Activity on the web, a phone or another computer is not reflected here in real time.

**How accurate are estimates?** Costs use available prices. Time-to-empty estimates depend on recent usage. Check the provider's bill for actual charges. Missing prices appear as 未知 (unknown).

**How do I get the capsule back?** Open the panel from the Windows system tray or Mac menu bar. If a notch or crowded menu bar hides the icon, reopen FullBar from Finder. Turn on **桌面胶囊** in Settings. A pinned panel stays open until you close it or a full-screen app takes over.

**How do I uninstall?** Turn off launch at login and quit. Use Settings → Apps on Windows or move FullBar to the Trash on Mac.

<details>
<summary>Optional removal of local data</summary>

Removing the following folders erases local history. Back up anything you want to keep first.

- Windows uses `%APPDATA%\app.fullbar.desktop` and `%LOCALAPPDATA%\app.fullbar.desktop`.
- macOS uses `~/Library/Application Support/app.fullbar.desktop/`, `~/Library/Caches/app.fullbar.desktop/` and `~/Library/WebKit/app.fullbar.desktop/`. If launch at login was left on, check `~/Library/LaunchAgents/FullBar.plist`.
- If you saved a DeepSeek key, search for `usage-cockpit` in Credential Manager or Keychain Access. Remove only the matching FullBar entry.

</details>

## Development

Use Node.js 24 to match GitHub Actions, Rust stable and the [Tauri prerequisites](https://tauri.app/start/prerequisites/). Windows needs Visual Studio's Desktop development with C++ workload and WebView2. macOS needs Xcode Command Line Tools.

```sh
npm ci
npm run dev          # browser preview with sample data
npx tauri dev        # desktop version, uses local permissions and data
npm test
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
npm run audit:public
```

- Run `npm run build` followed by `node scripts/build-preview.mjs FullBar.html` for a standalone offline demo.
- For a local installer, use `npx tauri build --config src-tauri/tauri.no-updater.conf.json`. This writes to `src-tauri/target/release/bundle/` without producing update signatures.
- [GitHub Actions](.github/workflows/release.yml) builds release installers and signs the updates. See the [macOS notes](docs/dev/macos.md) and [release instructions](docs/dev/release.md) in Chinese.

## Sponsor

If FullBar helps you, you can buy the author a coffee (WeChat Pay / Alipay only for now).

<p align="center">
  <img src="docs/images/sponsor-wechat.png" width="200" alt="WeChat Pay QR code">
  <img src="docs/images/sponsor-alipay.jpg" width="200" alt="Alipay QR code">
</p>

## License & credits

[MIT](LICENSE). Derived from [codex-cockpit](https://github.com/HouSiyuan2001/codex-cockpit), itself based on [Quota Float](https://github.com/silverlion2/quota-float). Upstream notices are kept in LICENSE. Third-party notices are in [docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md).

> FullBar is an independent community project. Product names belong to their respective owners. Listing a tool does not imply endorsement.
