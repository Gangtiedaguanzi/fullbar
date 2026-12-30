<p align="center"><img src="docs/images/icon.png" width="108" alt=""></p>
<h1 align="center">满格 · FullBar</h1>
<p align="center">作者与维护者　<a href="https://github.com/Gangtiedaguanzi"><b>Gangtiedaguanzi</b></a></p>
<p align="center"><b>你的 AI 电量条</b><br>开工前看一眼，哪家还剩几格、几点重置、今天用了多少。</p>
<p align="center">Windows · macOS　｜　数据只存本机　｜　免费开源</p>
<p align="center"><a href="https://github.com/Gangtiedaguanzi/fullbar/releases/latest"><b>下载最新版</b></a>　·　<a href="#安装">安装和更新</a>　·　<a href="https://github.com/Gangtiedaguanzi/fullbar/releases">版本记录</a>　·　<a href="README.en.md">English</a></p>

<p align="center"><img src="docs/images/hero.jpg" width="840" alt="满格的八平台总览，胶囊显示智谱 ZCode 的 5 小时余量和重置时间"><br><sub>截图使用虚构数据。界面支持浅色、深色和跟随系统。</sub></p>

## 0.2.1 新增智谱 ZCode 和 MiniMax Code

上图中，智谱的 5 小时额度还剩 48%。想知道本周还剩多少？点一下胶囊左边的圆环，就能切到本周。打开面板，还能看这台电脑今天用了多少 token。

- **只看自己用的工具。** 现在支持八个客户端。只有一个时直接打开详情，多个时可以在总览里快速切换。
- **用量和余量分开选。** 智谱 ZCode 和 MiniMax Code 都有独立页面。只看本机用量无需订阅密钥。想看中国区订阅余量，可以分别连接，也可以只查订阅。
- **从用量找到项目。** WorkBuddy 记录里有工作目录时，任务页显示文件夹名。缓存读取有明确记录时才显示命中率。

## 安装

**已经装了满格？** 在设置底部找到「版本」，点「检查」，看到新版本后点「更新」。Mac 请先将 FullBar 放进「应用程序」。也可以从 [GitHub Releases](https://github.com/Gangtiedaguanzi/fullbar/releases/latest) 下载最新版手动安装。

| 系统 | 下载文件 | 打开方式 |
|---|---|---|
| Windows 10 / 11，x64 | 文件名以 `_x64-setup.exe` 结尾 | 双击安装到当前用户。缺少 WebView2 时安装器会引导安装 |
| macOS 11 及以上，Apple 芯片和 Intel | 文件名以 `_universal.dmg` 结尾 | 打开磁盘映像，把 FullBar 拖到「应用程序」再打开 |

安装包暂无 Windows 发布者签名和 Apple 开发者签名，系统可能提示无法验证。请核对来源，只安装你信任的文件。应用内更新另外使用签名校验。`latest.json`、`.sig` 和 `.app.tar.gz` 供更新程序使用，手动安装只要表中对应的文件。

<details>
<summary>也可以用一行命令安装或更新</summary>

在自己的电脑上打开系统终端。命令会下载并运行仓库中的脚本，请先看 [Windows 脚本](install.ps1) 或 [Mac 脚本](install.sh)，确认脚本来源与安装位置。AI 工具的隔离终端可能把应用装到临时目录。

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.ps1 | iex
```

**macOS 终端**

```sh
curl -fsSL https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.sh | sh
```

</details>

## 从一颗胶囊开始

第一次打开时，先在欢迎页选好可以读取的项目。把鼠标停在开关上能看见数据来源。确认「开机启动」和「检查更新」的选择后，点「开始使用」。首轮统计需要一点时间。以后遇到新的读取项，可以在「确认读取权限」里保存选择或暂不开启。

<p align="center"><img src="docs/images/capsule.jpg" width="620" alt="八个客户端的深浅色胶囊，分别显示额度、余额或今日用量"></p>

在胶囊上滚动鼠标滚轮切换平台。点开胶囊，查看近期用量、缓存命中率和成本估算。活动图的「每天」和「累计」用方格表示，「每周」用柱状图表示。

<p align="center"><img src="docs/images/panel.jpg" width="900" alt="智谱 ZCode 和 MiniMax Code 各自的订阅余量、本机用量和活动图"></p>

**只用一家，或者只想查订阅？** 左图只显示 MiniMax Code，直接进入详情。右图只连接两项订阅，没有授权读取本机用量，因此不显示任务和缓存数据。

<p align="center"><img src="docs/images/subset.jpg" width="900" alt="左侧为单独使用 MiniMax Code，右侧只显示智谱和 MiniMax 订阅余量"></p>

**哪些任务用了 GLM？** 在任务页输入「智谱」，只统计匹配模型的用量。也可以按项目、工具或会话 ID 查找。左图只看 WorkBuddy 的任务，右图在所有工具中搜索「智谱」。同一模型可以由不同工具调用，实际扣费以服务商账单为准。

<p align="center"><img src="docs/images/tasks.jpg" width="900" alt="WorkBuddy 项目列表和跨工具筛选智谱模型的结果"></p>

## 每个数字从哪来

| 工具 | 本机记录 | 额度或余额 |
|---|---|---|
| Codex | 本机会话的用量和额度快照 | 跟随本机记录更新，不主动联网查询 |
| Claude Code | 会话用量 | 允许后用 Claude Code 的登录向 `api.anthropic.com` 查询 |
| Antigravity | 会话用量和项目文件夹名 | 连接本机正在运行的服务。按服务返回的额度组分别展示 |
| DeepSeek Harness | 会话用量 | 允许后用你的 API key 向 `api.deepseek.com` 查询余额 |
| Grok Build | `usage.json` 中的用量 | 胶囊显示今日用量，本机记录不提供订阅剩余百分比 |
| WorkBuddy | 主任务和子任务用量、可用的项目文件夹名 | 胶囊显示今日用量 |
| 智谱 ZCode | 本机用量表中的任务、模型和 token 数 | 可连接中国区 GLM Coding Plan |
| MiniMax Code | 本机用量表中的任务、模型和 token 数 | 可连接中国区 M Plan |

**两项订阅都由你主动查询。** 在设置中选择 MiniMax M Plan（`api.minimax.cn`）或智谱 GLM Coding Plan（`open.bigmodel.cn`），使用相应的中国区订阅密钥查询。两家可以各自刷新、断开。密钥只在内存中使用，断开对应查询或退出应用即清除。订阅余量不会再计入任务用量。

<p align="center"><img src="docs/images/settings.jpg" width="900" alt="八平台的显示、记录和额度控制，订阅管理与 Mac 桌面偏好"></p>

## 隐私与权限

- 在设置里关掉「显示」可以隐藏平台。要停止已授权的读取，请另外关闭「记录」或「额度」。手动连接的订阅可以在对应行点「断开」。
- 无需注册 FullBar 账号。没有统计上报或云同步。设置与用量保存在本机，查询额度、登录和检查更新等操作会联系相应服务。
- 对其他工具的用量记录只读，提取时间、模型、token 数、会话标识、工作目录名等元数据。不会把对话正文和标题记入账本或展示出来。
- Claude 的「连接」和可选后台续期交给本机 Claude Code 完成。FullBar 不另存 Claude 的登录。Mac 钥匙串可能询问是否允许访问。
- 手动保存的 DeepSeek key 放在系统凭据管理器或钥匙串中。也可使用 `DEEPSEEK_API_KEY`。使用 Harness 保存的 key 需要单独允许。
- 自动检查更新可在设置里关闭，仍能手动检查。发现安全问题请按 [安全说明](SECURITY.md) 私下反馈。

## 常见问题

**为什么看不到缓存命中率？** 有些记录没有提供缓存读取量。有输入但读取量缺失时显示「—」。没有输入时不计算命中率。明确记录了零命中且有输入时，才显示 0%。旧记录里缺失的数据可能无法补齐。

**为什么有本机用量却没有订阅百分比？** 两组数据来源不同。智谱和 MiniMax 需要在设置中单独连接订阅，才会显示服务返回的余量。胶囊优先显示剩得少的周期。读数过期后，请手动刷新。

**为什么旧额度显示「未同步」？** 历史读数不能证明当前还剩多少。恢复数据来源后再刷新。Codex 需要这台电脑产生新记录，手机、网页或其他电脑上的使用不会在这里实时同步。

**成本和耗尽时间准吗？** 按有价格的用量估算成本，用近期消耗速度估计时间。订阅费用、赠送额度等可能与估算不同，以服务商账单为准。缺少可靠价格时显示「未知」，不能按零元理解。

**隐藏了胶囊怎么找回来？** Windows 从系统托盘打开，Mac 从菜单栏打开。菜单栏图标被刘海或其他图标挡住时，在访达里再次打开 FullBar。然后在设置里打开「桌面胶囊」。面板固定时暂停自动收起。

**如何卸载？** 先在设置里关闭「开机启动」并退出。Windows 在「设置 → 应用」卸载，Mac 把 FullBar 移至废纸篓。

<details>
<summary>需要彻底清理本机数据时</summary>

以下操作会删除本机历史，按需备份后再清理。

- Windows 的应用目录为 `%APPDATA%\app.fullbar.desktop` 和 `%LOCALAPPDATA%\app.fullbar.desktop`。
- Mac 的数据和缓存位于 `~/Library/Application Support/app.fullbar.desktop/`、`~/Library/Caches/app.fullbar.desktop/`、`~/Library/WebKit/app.fullbar.desktop/`。忘记关开机启动时，检查 `~/Library/LaunchAgents/FullBar.plist`。
- 手动保存过 DeepSeek key 的用户可以在 Windows 凭据管理器或 Mac 钥匙串中查找 `usage-cockpit`，只删除属于 FullBar 的对应条目。

</details>

## 开发

建议使用与 GitHub Actions 一致的 Node.js 24、Rust stable 和 [Tauri 所需的系统工具](https://tauri.app/start/prerequisites/)。Windows 需要 Visual Studio 的「使用 C++ 的桌面开发」和 WebView2，Mac 需要 Xcode 命令行工具。

```sh
npm ci
npm run dev          # 浏览器预览，只用示例数据
npx tauri dev        # 桌面版，启动后按设置读取本机数据
npm test
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
npm run audit:public
```

- 用 `npm run build` 和 `node scripts/build-preview.mjs FullBar.html` 生成可离线打开的单文件示例。
- 本地打包用 `npx tauri build --config src-tauri/tauri.no-updater.conf.json`，产物在 `src-tauri/target/release/bundle/`，不生成更新签名。
- 正式安装包和更新签名由 [GitHub Actions](.github/workflows/release.yml) 生成。另见 [macOS 说明](docs/dev/macos.md) 和 [发版步骤](docs/dev/release.md)。

## 赞助

觉得好用，可以请作者喝杯咖啡。

<p align="center">
  <img src="docs/images/sponsor-wechat.png" width="200" alt="微信收款码">
  <img src="docs/images/sponsor-alipay.jpg" width="200" alt="支付宝收款码">
</p>

## 许可证与致谢

[MIT](LICENSE)。基于 [codex-cockpit](https://github.com/HouSiyuan2001/codex-cockpit) 修改，它又基于 [Quota Float](https://github.com/silverlion2/quota-float)，上游的许可证声明保留在 LICENSE 里。第三方声明见 [docs/THIRD_PARTY_NOTICES.md](docs/THIRD_PARTY_NOTICES.md)。

> 满格是独立的社区项目。产品名称归各自所有者，提及平台仅为说明兼容性，不代表官方合作或背书。
