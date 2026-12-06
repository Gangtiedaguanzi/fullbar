<!-- Name: FullBar (Chinese: 满格, "full bars"). Tagline: Battery bars for your AI. Images live in docs/images/. -->
<p align="center">
  <img src="docs/images/icon.png" width="112" alt="">
</p>
<h1 align="center">FullBar</h1>
<p align="center"><b>Battery bars for your AI. Keep every AI at full bars.</b><br>Check your AI quota like your phone battery: how many bars are left, when they refill and what they cost, right on your desktop.</p>
<p align="center">Codex · Claude Code · Antigravity · DeepSeek　|　Windows · macOS　|　Local-first</p>
<p align="center"><a href="README.md">中文</a> · English</p>

<p align="center"><img src="docs/images/hero.jpg" alt="The capsule on the desktop with the glass panel open"></p>

## Why

If you use several AI coding assistants, every one of them meters you differently: a 5-hour window here, a weekly reset there, a prepaid balance somewhere else.
You usually find out you're out of quota halfway through a task, when the rate limit hits.

FullBar puts them all into a small capsule at the edge of your screen: **what's left, when it resets, and what it has cost you** — at a glance.

## Features

### Desktop capsule

<img src="docs/images/capsule.jpg" width="420" align="right" alt="">

- Lives at the edge of your screen and shows the **remaining quota** and **reset countdown** of the current platform
- Scroll to switch platforms; click the ring to switch between the 5-hour and weekly windows
- Drag it anywhere; it snaps to edges and remembers a position per display
- Turns yellow when it gets tight and red (with a short flash) when it's critical; fades out when idle
- Steps aside when an app goes full screen (Windows)

<br clear="right">

### Glass panel

Click the capsule and the panel grows out of it:

- **Quota**: remaining, used and reset time, for the 5-hour and weekly windows
- **Usage**: tokens for the last day, last 30 days and all time
- **Cost estimate**: based on each provider's public price list, with a daily bar chart
- **Activity calendar**: daily / weekly / all-time heatmaps
- **Overview**: all four platforms side by side
- Appearance: light and dark, following the system or set in Settings
- Materials: Mica / Acrylic on Windows, native vibrancy on macOS; every animation is a spring that follows your display's refresh rate

<p align="center"><img src="docs/images/panel.jpg" width="720" alt="Platform page in light and dark"></p>

### Tasks

Tokens and estimated cost per session × model; sub-agent usage is folded into its parent task.

<p align="center"><img src="docs/images/tasks.jpg" width="720" alt="Tasks page"></p>

## Supported platforms

| Platform | Read locally (metadata only) | Network (can be turned off) |
|---|---|---|
| Codex | Token counts and quota records in local session logs | None |
| Claude Code | Token counts in local session logs | 5-hour / weekly limits via Claude Code's own login (`api.anthropic.com`) |
| Antigravity | Token counts and project names in the local conversation database | Only Antigravity's own local service, for quota |
| DeepSeek (DeepSeek Harness) | Token counts in local session logs | Balance via your API key (`api.deepseek.com`) |

## Privacy & security

- **Local-first**: usage data and settings stay in the app's own data folder. No server, no account, no cloud sync, no analytics. The only network calls are the quota / balance checks in the table above and the update check below, and each can be turned off.
- **Metadata only**: from session logs it reads time, model, token counts, session id and working-folder name. **It never reads, stores or shows conversation content or titles.**
- **Opt-in, item by item**: on first launch it lists what each item reads and which address it contacts. Items you don't allow are never read (it only checks whether the tool is installed), and everything can be turned off in Settings.
- **Credentials stay put**: Claude limits use the login Claude Code already saved, used in memory only — never copied, logged or displayed. A DeepSeek key you paste goes into the system credential store / Keychain.
- **Read-only**: it never changes any AI tool's files or settings, and opens their logs in shared mode.
- **Update check**: on launch and every 12 hours it asks github.com whether a new version exists; you can turn this off in Settings.
- **Light on your machine**: background low-priority thread, rate-limited, incremental reads.
- The source is open for review; to report a security issue see [SECURITY.md](SECURITY.md).

## Install

### Option 1: one command (easiest, and what to hand to an AI agent)

**Windows**: open PowerShell, paste and press Enter:

```powershell
irm https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.ps1 | iex
```

**macOS**: open Terminal, paste and press Enter:

```sh
curl -fsSL https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.sh | sh
```

It downloads the latest release, installs it and opens it in a few seconds; run it again to update. On a Mac, if an earlier double-click was blocked, click **Done** on that message first, then run the command. Files fetched from the command line carry no "downloaded from the internet" mark, so you won't hit the system prompts described in option 2 (the installer itself is still not code-signed). The scripts are a few dozen lines; read them first if you like: [install.ps1](install.ps1), [install.sh](install.sh).

**Let an AI install it**: send this to an AI agent that can run commands on your computer (Codex, Claude Code, ...):

> Install FullBar for me. The repository is https://github.com/Gangtiedaguanzi/fullbar — run the one-line install command for my system from the "Install" section of its README in a terminal, and tell me the result.

Chat-only assistants that cannot run commands (such as ChatGPT on the web) can't do this; use option 2.

### Option 2: download the installer

Download the latest build from [Releases](../../releases):

**Windows 10 / 11**: run `FullBar_x.y.z_x64-setup.exe` (per-user install, no admin rights; WebView2 is installed automatically on older systems).
The installer isn't code-signed yet, so Windows may stop you twice. Both are expected:

1. **When downloading**: Edge may say "FullBar_0.1.0_x64-setup.exe isn't commonly downloaded" and hold the file back. Hover the item in the downloads list and click **… → Keep**; if it asks again, keep it.
2. **When running**: if SmartScreen says "Windows protected your PC", click **More info → Run anyway**.

**macOS 11+** (Intel and Apple silicon): open `FullBar_x.y.z_universal.dmg` and drag FullBar into Applications.
The app isn't signed with an Apple Developer ID, so macOS blocks it if you just open it. Do one of these, once:

- **Remove the mark first, and it won't be blocked**: **before** opening the dmg, run this in Terminal, then open the dmg, drag FullBar into Applications and open it normally.

```sh
xattr -d com.apple.quarantine ~/Downloads/FullBar_*_universal.dmg
```

- **Allow it after it is blocked**: the first launch says Apple **could not verify** FullBar. Click **Done** (not the blue "Move to Trash"), then open **System Settings → Privacy & Security**, scroll to the bottom, click **Open Anyway** and confirm. The button only appears after the app has been blocked once.

> The first time FullBar reads the Claude Code login, Keychain may ask for permission once. Choose "Always Allow".

## First launch

The welcome page lists the tools found on your machine, what each item reads and which address it contacts (hover for details). Click **Get started**, or switch off what you don't want first.

- **Claude limits**: if there's no Claude Code login on this machine, click **Connect** next to Claude and approve once in the browser (Claude Code keeps the login). Requires the Claude Code CLI.
- **DeepSeek balance**: uses the key saved by DeepSeek Harness if you have one; or paste a key on the DeepSeek page, or set `DEEPSEEK_API_KEY`.
- **Launch at login** and **Check for updates** are on by default.

The first scan of local logs takes a minute or two (longer for heavy users).

## FAQ

**Is the cost accurate?** It's an estimate from public price lists and token counts, not a bill. On a subscription, read it as "what this would cost pay-as-you-go".

**Why does a platform say "not found"?** It isn't installed or used on this machine, or you didn't allow it.

**Can this get my account banned?** It only reads files on your own computer; the two network items just ask the official endpoints for quota and balance, with your own login / key, at a low rate.

**Why does the Codex quota say it needs a refresh?** Codex limits come only from the session logs on this computer: they refresh after you use Codex here. Usage from cloud tasks, the web, your phone or other computers doesn't show up.

**How do I uninstall?** First turn off **Launch at login** in FullBar's Settings, then:

- **Windows**: uninstall FullBar from Settings → Apps. To remove everything, also delete `%APPDATA%\app.fullbar.desktop` and `%LOCALAPPDATA%\app.fullbar.desktop`; if you pasted a DeepSeek key, remove the entry containing `usage-cockpit` under Credential Manager → Windows Credentials.
- **macOS**: drag FullBar to the Trash. To remove everything, also delete `~/Library/Application Support/app.fullbar.desktop/` and the two small cache folders `~/Library/Caches/app.fullbar.desktop/` and `~/Library/WebKit/app.fullbar.desktop/`; if you pasted a DeepSeek key, search Keychain Access for `usage-cockpit` and delete it. If you forgot to turn off Launch at login first, delete `~/Library/LaunchAgents/FullBar.plist` so macOS stops trying to start it at login.

## Development

Install first (details in [Tauri's prerequisites](https://tauri.app/start/prerequisites/)):

- Node.js 20.19+ or 22.12+
- Rust stable (via [rustup](https://rustup.rs))
- Windows: Visual Studio Build Tools with "Desktop development with C++"; WebView2 is usually already on Windows 10 / 11
- macOS: Xcode Command Line Tools (`xcode-select --install`)

```sh
npm ci
npm run dev          # UI in the browser with sample data
npx tauri dev        # desktop app
npm test
cargo test --lib --manifest-path src-tauri/Cargo.toml
npm run audit:public # privacy scan before publishing

# Build an installer locally (output in src-tauri/target/release/bundle/)
npx tauri build --config src-tauri/tauri.no-updater.conf.json
```

- Local builds need `--config src-tauri/tauri.no-updater.conf.json`: without the updater signing key, a plain `npx tauri build` fails at the last step with "A public key has been found, but no private key". The resulting app is complete; it just ships without auto-update files.
- Official installers are built on GitHub Actions (`.github/workflows/release.yml`, with updater signatures); macOS notes in [docs/dev/macos.md](docs/dev/macos.md), release steps in [docs/dev/release.md](docs/dev/release.md) (Chinese).

## Sponsor

If FullBar helps you, you can buy the author a coffee (WeChat Pay / Alipay only for now).

<p align="center">
  <img src="docs/images/sponsor-wechat.png" width="200" alt="WeChat Pay QR code">
  <img src="docs/images/sponsor-alipay.jpg" width="200" alt="Alipay QR code">
</p>

## License & credits

[MIT](LICENSE). Derived from [codex-cockpit](https://github.com/HouSiyuan2001/codex-cockpit), itself based on [Quota Float](https://github.com/silverlion2/quota-float); upstream notices are kept in LICENSE. Third-party notices: [docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md).

> An independent community project. Not affiliated with, or endorsed by, OpenAI, Anthropic, Google or DeepSeek. Product names belong to their owners.
