<p align="center"><img src="docs/images/icon.png" width="108" alt=""></p>
<h1 align="center">FullBar · 满格</h1>
<p align="center">Created and maintained by <a href="https://github.com/Gangtiedaguanzi"><b>Gangtiedaguanzi</b></a></p>
<p align="center"><b>Battery bars for your AI</b><br>See how much quota you have left, when it resets and how many tokens you used today.</p>
<p align="center">Windows · macOS　｜　Local-first　｜　Free and open source</p>
<p align="center"><a href="https://github.com/Gangtiedaguanzi/fullbar/releases/latest"><b>Download the latest release</b></a>　·　<a href="#install">Install or update</a>　·　<a href="https://github.com/Gangtiedaguanzi/fullbar/releases">Release history</a>　·　<a href="README.md">中文</a></p>

<p align="center"><img src="docs/images/hero.jpg" width="840" alt="The eight-tool overview with the five-hour ZCode allowance in the capsule"><br><sub>The app interface is in Chinese. Screenshots use fictional data. Choose light, dark or system appearance.</sub></p>

## ZCode and MiniMax Code join FullBar in 0.2.1

The capsule above shows 48% left in the five-hour ZCode window. Click the ring to see the weekly allowance, or open the panel to check today's token count on this computer.

- **Choose your tools.** FullBar supports eight clients. With one connected, it opens that tool's details directly. With several, you can switch between them in the overview.
- **Choose what to track.** ZCode and MiniMax Code each have a dedicated page. View local usage without a subscription key, connect either mainland China plan, or check allowances alone.
- **Find the project.** WorkBuddy tasks show the folder name when a working directory is available. Cache hit rates appear when the source reports enough data.

## Install

**Upgrading from an earlier version?** Open Settings and click **检查** next to the version number. Choose **更新** when the update appears. On Mac, put FullBar in Applications first. You can also download an installer from [GitHub Releases](https://github.com/Gangtiedaguanzi/fullbar/releases/latest).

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

<p align="center"><img src="docs/images/capsule.jpg" width="620" alt="Capsules for all eight tools showing remaining quota, balance or today's token count"></p>

Scroll on the capsule to change tools. Click the ring to switch between weekly and five-hour windows when both exist. Click the capsule to open the panel for usage, cache hit rates and estimated cost. Activity uses a grid for daily and cumulative views and bars for weekly totals.

<p align="center"><img src="docs/images/panel.jpg" width="900" alt="Separate ZCode and MiniMax Code pages with local usage and subscription balances"></p>

**Use just one client or only check allowances?** On the left, MiniMax Code opens directly. On the right, two plans are connected with local usage access off. Task history and cache statistics stay hidden.

<p align="center"><img src="docs/images/subset.jpg" width="900" alt="A single MiniMax Code client and a setup with two subscriptions only"></p>

**Which tasks used GLM?** Search for 智谱 to total only the matching models across tools. You can also search by project, tool or session ID. Several tools can use the same model. Check the provider's bill to confirm actual charges.

<p align="center"><img src="docs/images/tasks.jpg" width="900" alt="WorkBuddy tasks by project on the left and a GLM model search across tools on the right"></p>

## Data sources

| Tool | Local records | Quota or balance |
|---|---|---|
| Codex | Local usage and quota snapshots | Updated by local sessions. No separate network request. |
| Claude Code | Session usage | With permission, uses Claude Code's login at `api.anthropic.com`. |
| Antigravity | Usage and project folder names | Queries the running service on this computer. Shows available quota pools separately. |
| DeepSeek Harness | Session usage | With permission, checks your balance at `api.deepseek.com` with your API key. |
| Grok Build | Usage metadata in `usage.json` | Shows today's tokens. Local records don't supply a subscription percentage. |
| WorkBuddy | Local tasks, subagents and project folder names when available | Shows today's tokens. |
| Zhipu ZCode | Tasks, models and token counts from the local usage table | Optional GLM Coding Plan for mainland China. |
| MiniMax Code | Tasks, models and token counts from the local usage table | Optional M Plan for mainland China. |

**Optional manual plan checks.** Use a mainland China subscription key for MiniMax M Plan (`api.minimax.cn`) or Zhipu GLM Coding Plan (`open.bigmodel.cn`) in Settings. Refresh or disconnect each independently. The key stays in memory until you disconnect that plan or quit the app. Plan readings do not add tokens to task totals.

<p align="center"><img src="docs/images/settings.jpg" width="900" alt="Visibility and access controls, manual plan checks and Mac desktop preferences"></p>

## Privacy and permissions

- Hiding a tool only changes what is shown. Turn off its usage or quota permissions to stop reading it. Disconnect manually linked plans individually in Settings.
- No FullBar account, telemetry or cloud sync. Settings and usage stay on the device. Enabled quota checks, sign-in and updates contact their respective services.
- FullBar opens usage records read-only. It extracts metadata such as time, model, token counts, session identifiers and working folder names. It does not store or display conversation text or titles.
- Claude Code handles sign-in and optional background renewal. FullBar does not save another copy of the login. macOS may prompt for Keychain access.
- A manually saved DeepSeek key goes into Windows Credential Manager or macOS Keychain. The app also supports `DEEPSEEK_API_KEY`. Reading the key saved by Harness requires separate permission.
- You can disable automatic checks and still check for updates manually. Report security concerns privately as described in [SECURITY.md](SECURITY.md).

## FAQ

**Why is the cache hit rate missing?** FullBar shows a dash when cache reads are missing and skips the calculation when there is no input. A zero rate requires a known zero with positive input. Incomplete older records may stay incomplete.

**Why do I see local usage but no percentage?** Connect the corresponding mainland China plan in Settings to see the allowance for ZCode or MiniMax Code. The capsule starts with the lower remaining percentage. Refresh the reading manually when it expires.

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
