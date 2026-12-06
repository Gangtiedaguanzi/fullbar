<!-- 应用名：中文"满格"，英文"FullBar"；一句话介绍"你的 AI 电量条"（12-06 定）。图片在 docs/images/，全部是示例数据。 -->
<p align="center">
  <img src="docs/images/icon.png" width="112" alt="">
</p>
<h1 align="center">满格 · FullBar</h1>
<p align="center"><b>你的 AI 电量条。让每个 AI 都满格。</b><br>像看手机电量一样看 AI 额度：还剩几格、几点充满、花了多少，桌面上一眼看清。</p>
<p align="center">Codex · Claude Code · Antigravity · DeepSeek　｜　Windows · macOS　｜　数据只存本机</p>
<p align="center">中文 · <a href="README.en.md">English</a></p>

<p align="center"><img src="docs/images/hero.jpg" alt="桌面上的胶囊和展开的毛玻璃面板"></p>

## 为什么做它

同时开着好几个 AI 编程助手，每家的额度窗口都不一样：有的 5 小时一轮，有的按周重置，有的按余额扣。
最常见的结局是：活干到一半，突然被限流，才知道额度早就见底了。

满格把它们收进屏幕边的一颗小胶囊里：**还剩多少、什么时候重置、这个月花了多少**，看一眼就知道。

## 它能做什么

### 桌面胶囊

<img src="docs/images/capsule.jpg" width="420" align="right" alt="">

- 常驻屏幕边，显示当前平台的**剩余额度**和**重置倒计时**
- 滚轮切换平台，点圆环切换 5 小时 / 每周额度
- 拖到哪停哪，自动贴边，多块屏幕各记各的位置
- 额度偏紧变黄、告急变红并闪一下；空闲时自动变淡，不打扰
- 有程序全屏时自动让开（Windows）

<br clear="right">

### 毛玻璃面板

点一下胶囊，面板从胶囊里"长"出来：

- **额度**：剩余、已用、重置时间，5 小时和每周窗口分开看
- **用量**：近 1 天、近 30 天、累计 token
- **成本估算**：按各家公开价目表估算，按天柱状图
- **活动日历**：每天 / 每周 / 累计三种视图的热力图
- **总览**：四个平台放在一页比较
- 外观：浅色 / 深色两套，跟随系统，也可以在设置里手动选
- 材质：Windows 用 Mica / Acrylic 毛玻璃，macOS 用系统原生模糊；动效全部是弹簧曲线，跟随屏幕刷新率

<p align="center"><img src="docs/images/panel.jpg" width="720" alt="平台页：浅色和深色"></p>

### 任务页

按"会话 × 模型"列出每个任务用了多少 token、估算花了多少钱；子 agent 的用量自动并进它的主任务。

<p align="center"><img src="docs/images/tasks.jpg" width="720" alt="任务页"></p>

## 支持的平台

| 平台 | 本地读取（只取元数据） | 联网（可在设置里关） |
|---|---|---|
| Codex | 本机会话记录里的 token 数和额度记录 | 不联网 |
| Claude Code | 本机会话记录里的 token 数 | 用 Claude Code 自己的登录查 5 小时 / 每周额度（`api.anthropic.com`） |
| Antigravity | 本机对话库里的 token 数和项目名 | 只连本机 Antigravity 自带的服务查额度 |
| DeepSeek（DeepSeek Harness） | 本机会话记录里的 token 数 | 用你的 API key 查余额（`api.deepseek.com`） |

## 隐私与安全

- **数据只存本机**：用量和设置只存在本机的 App 数据目录里，没有服务器、没有账号、没有云同步、没有统计上报。联网的只有上面表里的额度 / 余额查询和下面的检查更新，都能关。
- **只读元数据**：会话记录里只取时间、模型、token 数、会话 id、工作目录名；**不读、不存、不显示对话内容和会话标题**。
- **每一项都要你同意**：第一次启动时逐项列出读什么、连哪个网址；没同意的项不会读取（只检测工具装没装）。设置里随时能关。
- **凭据不落盘**：Claude 额度用 Claude Code 自己保存的登录，只在内存里用一下，不另存、不打日志、不显示；DeepSeek 的 key 存在系统凭据管理器 / 钥匙串里。
- **只读不改**：不修改任何 AI 工具的文件和配置；读别的程序的日志时允许它同时写入。
- **检查更新**：启动后和每 12 小时连一次 github.com，看有没有新版本；可以在设置里关。
- **不拖慢电脑**：后台低优先级线程、限速、增量读取，只读新增的部分。
- 源码公开，欢迎审查；发现安全问题请看 [SECURITY.md](SECURITY.md)。

## 安装

### 方法一：一行命令（最省事，也适合交给 AI）

**Windows**：打开 PowerShell，粘贴后回车：

```powershell
irm https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.ps1 | iex
```

**macOS**：打开"终端"，粘贴后回车：

```sh
curl -fsSL https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.sh | sh
```

它会自动下载最新版、装好并打开，十几秒完成；以后要更新，再运行一次。Mac 上如果之前双击打开被拦过，先在那个提示上点“完成”，再运行这行命令。命令行下载的文件不带"来自互联网"的标记，所以不会遇到方法二里的系统拦截（安装包本身同样没有代码签名）。脚本只有几十行，可以先看再运行：[install.ps1](install.ps1)、[install.sh](install.sh)。

**让 AI 帮你装**：把下面这段话发给能操作你电脑的 AI 助手（Codex、Claude Code 等）：

> 帮我安装 FullBar（满格）。仓库是 https://github.com/Gangtiedaguanzi/fullbar ，请按 README"安装"一节里对应我系统的那一行命令，在终端里运行，装完告诉我结果。

只能聊天、不能操作电脑的 AI（比如 ChatGPT 网页版）装不了，请用方法二。

### 方法二：下载安装包

到 [Releases](../../releases) 下载最新版：

**Windows 10 / 11**：下载 `FullBar_x.y.z_x64-setup.exe`，双击安装（装在当前用户下，不需要管理员权限；没有 WebView2 的老系统会自动装上）。
安装包还没有代码签名，Windows 可能拦两次，都是正常现象：

1. **下载时**：Edge 可能提示"通常不会下载 FullBar_0.1.0_x64-setup.exe"，先不把文件给你。在下载列表里把鼠标移到这一条上，点 **… → 保留**；如果再让你确认，继续选保留。
2. **运行时**：弹出"Windows 已保护你的电脑"，点 **更多信息 → 仍要运行**。

**macOS 11 及以上**（Intel 和 Apple 芯片）：下载 `FullBar_x.y.z_universal.dmg`，把 FullBar 拖进"应用程序"。
安装包没有苹果开发者签名，直接打开会被系统拦下。下面两种办法任选一种，只要做一次：

- **先去掉标记，就不会被拦**：打开 dmg **之前**，在终端运行下面这行，然后再打开 dmg、拖进"应用程序"、正常打开。

```sh
xattr -d com.apple.quarantine ~/Downloads/FullBar_*_universal.dmg
```

- **被拦之后放行**：第一次双击打开会提示 Apple **无法验证** FullBar。点 **完成**（不要点蓝色的"移到废纸篓"），再到 **系统设置 → 隐私与安全性**，在页面最下面点 **仍要打开**，再确认一次。这个按钮要先被拦过一次才会出现。

> 第一次读取 Claude Code 的登录时，钥匙串可能问一次是否允许，点"始终允许"即可。

## 第一次打开

欢迎页会列出本机检测到的工具，以及每一项读什么、连哪个网址（鼠标悬停看说明）。点 **开始使用** 就好；不想用的项先关掉。

- **Claude 额度**：本机没有 Claude Code 的登录时，点 Claude 旁边的 **连接**，在浏览器里点一次同意（登录由 Claude Code 自己保存）。需要装有 Claude Code 命令行。
- **DeepSeek 余额**：装了 DeepSeek Harness 并保存过 API key 的，可以直接用它；也可以在 DeepSeek 页粘贴一个 key，或设环境变量 `DEEPSEEK_API_KEY`。
- **开机启动**、**检查更新**：默认打开，可以取消。

第一次读取本机记录要一两分钟（重度用户更久），读完自动显示。

## 常见问题

**成本准吗？** 是按各家公开价目表和 token 数算出的估算，不是账单；订阅制用户可以把它当成"如果按量付费要花多少"。

**为什么有的平台显示"即将支持"或"未找到"？** 本机没装、没用过，或者你没有授权读取它。

**会不会被各家封号？** 本地只读自己电脑上的记录；联网的两项只查额度和余额，用的是官方接口和你自己的登录 / key，频率很低。

**Codex 额度为什么显示"待刷新"？** Codex 的额度只来自这台电脑上的会话日志：在这台电脑上用一次 Codex 才会刷新；云端任务、网页、手机和别的电脑上用掉的额度，这里看不到。

**怎么卸载？** 先在 FullBar 的设置里关掉 **开机启动**，再卸载：

- **Windows**：到"设置 → 应用"里卸载 FullBar。要清干净，再手动删数据目录 `%APPDATA%\app.fullbar.desktop` 和 `%LOCALAPPDATA%\app.fullbar.desktop`；粘贴过 DeepSeek key 的，到"凭据管理器 → Windows 凭据"里删掉名字带 `usage-cockpit` 的那一条。
- **macOS**：把 FullBar 拖进废纸篓。要清干净，再删数据目录 `~/Library/Application Support/app.fullbar.desktop/`，以及两个很小的缓存目录 `~/Library/Caches/app.fullbar.desktop/`、`~/Library/WebKit/app.fullbar.desktop/`；粘贴过 DeepSeek key 的，在"钥匙串访问"里搜 `usage-cockpit` 删掉。如果卸载前忘了关开机启动，删掉 `~/Library/LaunchAgents/FullBar.plist`，否则登录时系统还会去找它。

## 开发

先装好（详见 [Tauri 的环境准备](https://tauri.app/start/prerequisites/)）：

- Node.js 20.19+ 或 22.12+
- Rust stable（用 [rustup](https://rustup.rs) 装）
- Windows：Visual Studio 生成工具，勾选"使用 C++ 的桌面开发"；WebView2 在 Windows 10 / 11 上一般已经有了
- macOS：Xcode 命令行工具（`xcode-select --install`）

```sh
npm ci
npm run dev          # 浏览器里看界面（示例数据）
npx tauri dev        # 桌面版
npm test             # 前端测试
cargo test --lib --manifest-path src-tauri/Cargo.toml
npm run audit:public # 发布前的隐私扫描

# 本地打安装包（产物在 src-tauri/target/release/bundle/）
npx tauri build --config src-tauri/tauri.no-updater.conf.json
```

- 本地打包要带 `--config src-tauri/tauri.no-updater.conf.json`：本机没有自动更新的签名私钥，直接 `npx tauri build` 会在最后一步报 "A public key has been found, but no private key" 并失败。这样打出来的包功能完整，只是不带自动更新文件。
- 界面预览单文件：`npm run build && node scripts/build-preview.mjs <输出.html>`。
- 正式发布的安装包由 GitHub Actions 打（`.github/workflows/release.yml`，带更新签名），macOS 说明见 [docs/dev/macos.md](docs/dev/macos.md)，发版步骤见 [docs/dev/release.md](docs/dev/release.md)。

## 赞助

觉得好用，可以请作者喝杯咖啡。

<p align="center">
  <img src="docs/images/sponsor-wechat.png" width="200" alt="微信收款码">
  <img src="docs/images/sponsor-alipay.jpg" width="200" alt="支付宝收款码">
</p>

## 许可证与致谢

[MIT](LICENSE)。基于 [codex-cockpit](https://github.com/HouSiyuan2001/codex-cockpit) 修改，它又基于 [Quota Float](https://github.com/silverlion2/quota-float)，上游的许可证声明保留在 LICENSE 里；第三方声明见 [docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md)。

> 独立社区项目，不是 OpenAI、Anthropic、Google 或 DeepSeek 的官方产品，和它们没有合作或背书关系。文中的产品名归各自所有者。
