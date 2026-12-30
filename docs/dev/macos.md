# macOS 开发与测试说明

## 0.2.1 当前行为

- 可隐藏桌面胶囊，并在菜单栏显示剩余百分比。刘海屏或菜单栏拥挤时，图标可能被系统遮挡。在访达中重新打开 FullBar 可唤回同一进程中的面板，保留胶囊偏好。
- 智谱和 MiniMax 可在两个有效周期之间切换。手选另一档后隐藏胶囊，再断开订阅时，菜单栏应清除失效的百分比。验收要分别记录辅助功能读数、图标是否可见与实体点击结果。
- 同屏进入全屏时收起面板，退出后仅恢复此前可见的胶囊。普通最大化应保持窗口可用。另测多显示器和不同桌面，不把窗口被其他桌面挡住算作收起成功。
- 更新前先把应用移入「应用程序」。应用内更新下载带独立签名的通用应用归档。手动安装使用 [最新版 DMG](https://github.com/Gangtiedaguanzi/fullbar/releases/latest)。旧版本记录保留在下文，当前安装方法见 [README](../../README.md#安装)。

Windows 是主要开发平台；macOS 版的代码用 `cfg(target_os = "macos")` 分支写成，由 GitHub Actions 的 macOS 机器编译和打包（`.github/workflows/check.yml`、`release.yml`）。这份说明给以后在 Mac 上调试的人。

## 1. 最省事的测试方式：不在 Mac 上装开发工具

1. 在 Actions 里手动运行 **Release**（或推一个 `v*` 标签），等 macOS 那一项跑完。
2. 下载产物里的 `.dmg`（universal，Intel 和 Apple 芯片都能用），把 FullBar 拖进"应用程序"。
3. 第一次打开会被系统拦截（安装包只有 ad-hoc 签名，没有开发者证书）：
   - 到"系统设置 → 隐私与安全性"，页面最下面点"仍要打开"，再确认一次；
   - 如果提示"已损坏，无法打开"，在终端运行：
     ```sh
     xattr -dr com.apple.quarantine /Applications/FullBar.app
     ```
4. 打开后按第 4 节逐项看。

## 2. 在 Mac 上本地编译（需要时）

- 需要：Xcode 命令行工具（`xcode-select --install`）、Rust（rustup）、Node 24。
- 建议不污染全局：把 `CARGO_HOME` / `RUSTUP_HOME` 指到一个专用目录，只在本项目的终端里 export；Node 用官方 tarball 解压到同一目录。npm 包装在项目内（`npm ci`），不要 `-g`。
- 先 `cd src-tauri && cargo check`，再 `npx tauri dev`。
- 打包：`npx tauri build --bundles app --config src-tauri/tauri.no-updater.conf.json`（产物在 `src-tauri/target/release/bundle/macos/`）。
  - 不加 `--config` 时，App 能打出来，但最后一步会报"A public key has been found, but no private key"，退出码是失败。更新签名的私钥只在仓库 Secrets 里，本地没有。
  - 打 dmg（`--bundles dmg`）时打包脚本会弹访达窗口，自己测只打 app 就够了。

## 3. 读取和联网（和 Windows 相同，都要用户在欢迎页授权）

| 项 | macOS 上的做法 |
|---|---|
| Claude 额度 | 先找 `~/.claude/.credentials.json`，没有就读钥匙串里 Claude Code 自己存的登录（通用密码，服务名 `Claude Code-credentials`，账户 = 登录用户名），只在内存里用来查 `GET https://api.anthropic.com/api/oauth/usage`。Claude Code 是用系统的 `/usr/bin/security` 命令建这个条目的，条目只信任这个命令，所以 App 也通过它读（`security find-generic-password … -w`）：不弹"输入钥匙串密码"的窗，换版本、重编译也不会再问（App 直接用 Security 框架读会弹，测试时用户输了登录密码也没通过）。 |
| Claude 一键连接 | 后台运行 `claude auth login --claudeai`，用户在浏览器里点同意，Claude Code 自己把登录存进钥匙串。程序查找位置：PATH、`~/.local/bin`、`/opt/homebrew/bin`、`/usr/local/bin`、`~/.claude/local`，最后是 Claude 桌面 App 自带的那份（`~/Library/Application Support/Claude/claude-code/<版本>/<哈希>/claude.app/Contents/MacOS/claude`，取版本最大的）：只在桌面 App 里用 Claude Code 的人不用另装命令行。 |
| Antigravity 额度 | 只读名字以 `language_server` 开头的进程的命令行，和 `~/.gemini/antigravity{,-cli}/daemon/hub_*.json` 里 pid 对得上的那份；只连 `127.0.0.1`。 |
| DeepSeek 余额 | key 存钥匙串（keyring crate）；或读 DeepSeek Harness 的 `$DSH_HOME/.credentials.yaml` 里的 `DEEPSEEK_API_KEY`（用户勾选时）；或环境变量 `DEEPSEEK_API_KEY`。 |
| 开机启动 | 用户勾选后装一个 LaunchAgent（`~/Library/LaunchAgents`）。 |
| App 数据 | `~/Library/Application Support/app.fullbar.desktop/`（改名前是 `app.usagecockpit.desktop/`，首次启动自动把旧目录里的设置和账本复制过来，旧目录不删） |

调试时如果要确认钥匙串条目的账户名，用 `security find-generic-password -s "Claude Code-credentials"`（**不带 `-w`**，只看属性，不打印密码）。

## 4. macOS 专用代码和要实测的点

| # | 内容 | 位置 | 看什么 |
|---|---|---|---|
| 1 | 面板原生模糊：`NSVisualEffectMaterial::HudWindow` + 20 圆角 | `winfx.rs::apply_panel_material`、`lib.rs::PANEL_SYSTEM_BLUR` | 圆角是否和前端 20px 一致；展开 / 收起动画时原生模糊层不跟 CSS clip-path 走，可能先出现完整的模糊矩形——难看的话改成展开时窗口透明度 0→1，或模糊层延后加 |
| 2 | Claude 登录读钥匙串 | `claude/quota.rs::keychain_credential` | 不弹窗（通过 `security` 命令读） |
| 3 | 后台线程降优先级 | `winfx.rs::lower_current_thread_priority`（`PRIO_DARWIN_BG`） | 首次补读时活动监视器里 CPU 占用低 |
| 4 | 只在菜单栏有图标 | `lib.rs` setup：`ActivationPolicy::Accessory`；`Info.plist` 的 `LSUIElement` | 程序坞和 ⌘Tab 里没有；菜单栏图标点一下开关面板 |
| 5 | 所有桌面（Space）可见 | `set_visible_on_all_workspaces(true)` | 切换桌面时胶囊跟着 |
| 6 | 拖动胶囊的松手判断 | `lib.rs::mouse_down`（`CGEventSourceButtonState`） | 拖动中途停顿不会提前贴边；松手离屏幕边 24pt 内贴边 |
| 7 | 多显示器记位置 | `placement.rs`、`lib.rs::restore_capsule` | 显示器名是否稳定（不稳定就换别的键） |
| 8 | 各工具的数据目录 | `dirs` crate | `~/.codex`、`~/.claude/projects`、`~/.gemini/antigravity`、`~/.dsh` 都能读到 |
| 9 | 透明窗口 | `tauri.conf.json` 的 `macOSPrivateApi: true` | 胶囊四周透明、没有白边 |
| 10 | 欢迎页的工具检测 | `common/consent.rs::detect` | Mac 上只看钥匙串条目在不在（`security` 不带 `-w`，不读内容、不弹窗）；没登录时 Claude 那行和 Claude 页出现"连接"按钮 |
| 11 | 有程序全屏时藏胶囊 | `fullscreen.rs`、`lib.rs::follow_fullscreen` | 看视频、演示、玩游戏全屏时胶囊藏起（面板开着也收起），退出全屏后回来；把菜单栏叫出来时不闪；Dock 自动隐藏时最大化的普通窗口不算全屏；外接屏上全屏不影响另一块屏上的胶囊 |
| 12 | 菜单栏单色模板图标 | `icons/tray-template.svg` → `tray-template.png`、`lib.rs::build_tray` | 浅色、深色菜单栏下颜色都跟着变；点开菜单时反色正常；大小和旁边的系统图标协调 |

### 实机验收结果（2026-12，Apple 芯片笔记本、macOS 26、只有内建屏）

| # | 结果 | 说明 |
|---|---|---|
| 1 | 修后通过 | 圆角和前端一致。原生模糊层是窗口里的一整块，前端的 clip-path 裁不到它，展开时会先闪出方形模糊底，或者先透明、后结霜。现在 Mac 上展开 / 收回的外形改由系统动画做：给窗口内容（模糊层 + 网页）挂同一个 Core Animation 遮罩，从胶囊长成面板，第一帧起就是毛玻璃（`winfx::animate_panel_shape`，弹簧参数和前端 `--ease-spring` 一致；`lib.rs::shape_panel` 展开播完摘掉遮罩），前端这时不动外形（`styles.css` 的 `material-vibrancy`）。HUD 材质偏深，Mac 上叠加的深色从 62–70% 降到 40–50% |
| 2 | 修后通过 | 测试机原先只在 Claude 桌面 App 里用 Claude Code：桌面版自带一份、用它自己的登录，没有独立命令行，钥匙串里也没有 "Claude Code-credentials"，额度显示"未登录"、设置里显示"未装命令行"（用量照常读）。装好官方命令行后"连接"成功，Claude Code 把登录存进钥匙串；但 App 用 keyring（Security 框架）读时 macOS 弹窗要钥匙串密码，用户输了登录密码也没通过，额度一直读不到。原因：Claude Code 用 `/usr/bin/security` 建条目，条目只信任这个命令。改成同样通过 `security` 读，不再弹窗；另外桌面 App 自带的 Claude Code 也算"已装"，只用桌面版的人点"连接"即可，不用另装。还修了两处：Mac 启动时只找登录文件、不看钥匙串，一启动就是"未登录"（改用 `quota::has_login`）；额度 10 分钟限频在"未登录 / 读取中"时也生效，刚登录完要干等（`claude/mod.rs::poll_quota` 这两种状态不限频，只查本机，找到登录才联网）。复验：不弹窗，打开面板即显示额度 |
| 3 | 通过 | 后台线程优先级为 4（PRIO_DARWIN_BG）；首次解压读取约 120 MB 的 Codex 记录一分钟内完成，读完 CPU 回到 0% |
| 4 | 通过 | `lsappinfo` 显示类型为 UIElement，不进程序坞和 ⌘Tab |
| 5 | 通过 | 切换桌面时胶囊跟着 |
| 6 | 修后通过 | 松手判断正常。面板开着时拖胶囊原先每个移动事件都重摆面板（挪位置 + 重设大小），很卡；现在面板打开期间挂成胶囊的子窗口（`winfx::attach_child`），由系统一起移动，停稳后在 `watch_capsule` 里再摆一次 |
| 7 | 部分 | 显示器名是 `Monitor #<型号号>`：同一块屏稳定，两块同型号外接屏会重名。没有外接屏，换屏未测 |
| 8 | 修后通过 | 新版 Codex 的会话文件是 zstd 压缩的 `rollout-*.jsonl.zst`，原先只认 `.jsonl`，显示"未找到数据"；现在 `codex/scan.rs::ingest_zst` 整份解压读取（变了就重读，按线程累计去重，不会重复计数），各平台共用 |
| 9 | 通过 | 胶囊顶部和左侧有很淡的亮边，是设计的高光边和发丝边，不明显，未改 |
| 10 | 通过 | 欢迎页检测正常，不弹钥匙串（改后 Mac 上也能显示 Claude 有没有登录） |
| 11 | 待实测 | 验收后新做的，做法见下面。只做了只读探测（没进全屏）：内建屏 1470×956 点、菜单栏 33 点，菜单栏和前台程序都认得出 |
| 12 | 待实测 | 验收后新做的，做法见下面 |

验收中另外发现并修掉的（共用代码，Windows 同样受益）：
- 矮屏上胶囊在中间时，上下都放不下 700 高的面板，面板被挤到屏幕边、整个压住胶囊，胶囊点不到、面板也收不起来（置顶关掉时更明显）。现在 `lib.rs::panel_side` 放到空间大的一边并缩矮。
- 胶囊挪过位置后再打开面板，展开动画会从上次胶囊所在的地方长出来。现在每次打开前先无过渡地回到收起态（`hooks.ts::usePanelPhase`、`styles.css` 的 `data-phase=closed`）。

Mac 上另外改的（Windows 不变）：
- 胶囊上用滚轮切平台：鼠标慢慢滚一格在 WebKit 里只有约 4 像素，过不了 40 像素的门槛，没反应；触控板一次轻扫连同惯性会连切好几格，4 个平台循环，看起来像乱跳。现在一次滚动手势只切一格，满 4 像素就切，停下 200ms 才算下一次（`lib/wheel.ts`）。

交给 Windows 那边的（共用界面，Mac 实测）：已解决。
- 换页动画：合并 aa119fb 之后，用户在 Mac 上觉得有三点不舒服：切完字闪一下或发虚、整体拖沓、过渡生硬或重影。Windows 在 08933c0 里按建议改了：
  - 每页从出现到卸掉一直是单独的合成层（`.page { will-change: opacity; }`），结尾不再撤层、重新栅格化。
  - 先出后进，共约 0.25s：旧页 0.1s 淡出，新页晚 0.07s 开始、用 0.18s 淡入，两页基本不叠。
  - 新页的额度条、大数字直接显示新值，底色 `--accent` 从 0.5s 改成 0.3s（Mac 的 `material-vibrancy` 那条规则一起改了）。

  合并 6461cb8 后在 Mac 上复验，三点都没有了。

合并 6461cb8 后在 Mac 上回归（2026-12-06），用户按清单看过，都正常：
- 换页动画：见上。
- 活动区：每天、每周、累计共用一套格子，每周改成柱状图。切换顺，不闪。
- 压缩会话：之前在 Mac 上已经读过压缩会话的账本，升级后记下压缩文件起读线（`zst_from_ms`），已读的数不变，升级前后合计和文件数都一致，没有重复计数。CPU 0–0.1%。
- 胶囊折叠成圆点：
  - 不贴边时，圆点停在胶囊左端原地。
  - 贴屏幕右边时，往右收、往左长。
  - Mac 上 `winfx::set_bounds` 分两步（先改大小、再挪位置），实测没看到错位。
- 全量审查的界面修改：
  - 没连的 DeepSeek 不出现在标签栏和胶囊滚轮里。
  - 额度旧了的数字变淡，用完显示"用完"。
  - 圆点中间是平台图标，悬停换成数字。

验收后补做的（表里 #11、#12）：

- **有程序全屏时藏胶囊**（`fullscreen.rs`，`lib.rs::follow_fullscreen` 在 Mac 上调它）。行为和 Windows 一样：`watch_capsule` 每秒看一次，胶囊所在的屏上有程序全屏就藏胶囊（面板开着也收起），全屏结束再拿出来；用户自己关掉的胶囊不替他打开。
  - 判断：前台程序（`NSWorkspace.frontmostApplication`，不是本程序）在胶囊那块屏上有窗口盖满整块屏。窗口列表用 `CGWindowListCopyWindowInfo`（只要屏上的、不含桌面），只取位置大小、层级、透明度、所属进程，不取标题，不需要屏幕录制权限。本程序的胶囊、面板、菜单栏图标按进程号排除；按胶囊中心找它在哪块屏，多屏时只看那一块。只看前台程序，是为了不把屏幕变暗、调色这类工具常驻的全屏透明层当成全屏（本机的 Dock 就常驻一个盖满整屏的层）。
  - 刘海屏：系统全屏的窗口从刘海下面开始，顶上空出一条菜单栏高的边，和 Dock 自动隐藏时最大化的普通窗口位置一样。所以普通层级（菜单栏之下）的窗口盖满了，还要满足其一才算：前台程序的显示选项（`NSApp.currentSystemPresentationOptions`，系统给的是当前活跃程序的）里有"全屏 / 隐藏菜单栏"；或者那块屏顶上没有菜单栏（全屏空间里菜单栏收起）。层级在菜单栏之上、整块盖住的（游戏、演示的无边框全屏）直接算。前一条管"把菜单栏叫出来时不闪"，后一条是前一条万一在新系统上取不到时的后备。菜单栏和 Dock 都设成自动隐藏时，最大化的窗口确实盖满整屏，也会藏胶囊（和 Windows 上盖满整台显示器的窗口一样算全屏）。
  - 系统全屏的程序在单独的桌面空间里。胶囊"所有桌面可见"（CanJoinAllSpaces），但没设 FullScreenAuxiliary，多半本来就不会出现在别的程序的全屏空间里；判断不看胶囊在不在屏上，藏起来以后照样知道何时退出全屏，回到普通桌面时再拿出来。
  - 负载：每秒一次窗口列表查询（几十个窗口，每个只读四个数）；有盖满的窗口时才到主线程问一次前台程序（AppKit 只在主线程调），最多等 500ms，问不到就维持原状。
  - 本机只读探测（不进全屏，只打印位置、层级、进程号）：`cargo test --lib --manifest-path src-tauri/Cargo.toml probe -- --ignored --nocapture`。
  - 要实测：Safari / Chrome 视频全屏、绿色按钮全屏、Keynote 播放各进出几次；全屏时把鼠标移到顶上叫出菜单栏，胶囊不该出现；三指切回普通桌面后胶囊回来；Dock 自动隐藏时把窗口"填满"屏幕，胶囊不该藏。
- **菜单栏单色模板图标**（`lib.rs::build_tray` 的 `icon_as_template(true)`，只在 Mac 上换图，Windows 托盘不变）。`icons/tray-template.svg` 取 `icon.svg` 的三段图形，全部实心、黑色、透明底；用 `swift scripts/mac-tray-icon.swift` 渲染成 36×36 的 `tray-template.png`（托盘库在 Mac 上把图标定成 18 点高，36px 正好是 2 倍屏的清晰度），编译时嵌进程序。颜色由系统按菜单栏深浅填。

dmg 里开过开机启动、之后路径失效的问题，在下面的全量测试修复里改了（`fix_autostart_path`）。

### Mac 全量测试后的修复（2026-12-06）

测试用系统 WebKit（WKWebView，和 App 同一个内核、同样的苹方 / SF 字体）跑全部情景，另查了网上 Mac 小工具常见的隐性问题。改了下面这些。

共用界面（Windows 也会变，合并时留意）：
- **四个平台都连时右上角按钮被挤出面板**（Mac 的 SF 字体比 Segoe 宽，标签栏 466px，只有 430px 可用）：标签栏放不下时逐级收紧——先把"Claude Code"缩成"Claude"，还放不下就只有当前页显示名字；全名放悬停提示。量在绘制前做完（`Panel.tsx` 的 `fit`）。`.p-actions` 不收缩、`.tabs` 可以收缩，按钮永远在面板里。
- **只连一个非 Codex 平台，第二次启动起打开面板停在"没有找到 Codex 数据"**：面板在快照到之前就建好，那时所有平台都算已连接，打开的页取了上次记下的平台（默认 Codex）。现在快照到了发现当前平台页没连，就换到第一个已连接的平台并记下来。
- **胶囊悬停用 `.hover` 类，不用 `:hover`**：Mac 上 App 不在前台时 WebKit 收不到鼠标离开，悬停样子会一直卡着；后台按光标位置补发（见下）。键盘聚焦改用 `:focus-visible`（鼠标点过胶囊上的按钮后按钮不再一直露着）。
- **胶囊和总览卡显示同一个额度**（`view.ts::headline`）：本周和 5 小时里剩得少的那个；按模型的周额度只在平台页细条和卡片悬停里看。之前 Claude 会出现胶囊 3%、平台页 9%、总览卡 1% 三个数。只有 5 小时额度的档位卡片也标"5h"。
- 任务页：每行 `memo`（连点"再显示 40 个"不再越点越卡，825 行时 141ms → 20ms 左右）；项目名被截断时悬停看全名；成本满 1 万美元不显示分（悬停看完整数）；只连一个平台时不放重复的平台筛选；首次读取时统计显示"—"不显示 0；模型色块改名 `.msw`（之前和设置页开关 `.sw` 撞名变灰）；`:has()` 换成类名。
- 平台页大数字：额度旧了变淡、告急变红（和胶囊、总览卡一致）。倒计时整天不写"0小时"。活动日历最多的一格总是最亮；成本图某天特别高时封顶（和每周柱一样，最多到第二高的 1.6 倍）。后台一直没回应时 1.2 秒后显示"正在读取"。
- 兜底：界面渲染出错时显示一块不透明的"重新加载"（之前透明窗口整块消失、胶囊找不回来）；窗口重新显示时马上刷新倒计时。
- `styles.css` 末尾加了老版本 WebKit 的后备写法（`linear()` 要 Safari 17.2、`color-mix()` 要 16.2、`aspect-ratio` 要 15，macOS 11 / 12 没升级 Safari 时缺）；`view.ts` 不再用 `Array.at`。`body` 手写 `-webkit-user-select`（开发服务器不补前缀，WebKit 不认不带前缀的写法，开发版里文字能被选中）。
- 设置页"版本"：在 dmg 里或被系统挪到随机路径时，有新版本显示"先移到应用程序"，不给一个注定失败的"更新"按钮。
- 全情景检查（`scripts/states-check.js`）加了两条：右上角按钮不出面板；只连一个、不指定打开哪页时落在它的页上。全情景预览加了这两个情景。

只在 Mac 上的：
- **摆窗口改用点（逻辑像素）**（`lib.rs` 的 `UNIT_IS_POINT`、`win_rect`、`set_win_pos`、`mon_area`；`winfx::set_bounds`）：Mac 上 Tauri 的"物理像素"按各屏自己的缩放比例换算，Retina 本接一块 1 倍外接屏时两块屏的物理坐标重叠，胶囊和面板会摆到错的屏上。Windows 照旧用物理像素。
- **胶囊悬停纠正**（`lib.rs::HoverWatch`）：每 250ms 看一次光标（`CGEventGetLocation`，不需要权限），光标动了才问胶囊窗口位置，进出变了发 `capsule-hover` 事件。
- **再打开一次 App**（从"应用程序"、Spotlight）：之前没反应，现在拿出胶囊并打开面板（`RunEvent::Reopen`）。
- **开机启动路径**：开着开机启动、记下的路径不是现在的（之前在 dmg 里开启过），启动时重写一次（`fix_autostart_path`）。
- **DeepSeek key 改用 `/usr/bin/security` 存取**（`ds/balance.rs::mac`）：keyring 建的条目只信任 App 自己，没有开发者签名的 App 每次更新"身份"都变，更新后一启动就弹钥匙串授权框；security 建的条目信任 security 本身，更新后不再弹。启动时只看条目在不在（不读 key、不弹框），取余额时才读；key 经标准输入传给 `security -i`，不出现在命令行参数里。旧版存的 key 第一次读时会弹一次（来自"security"），点"始终允许"后不再弹。Mac 上 key 只收字母、数字和 `-_.`。`keyring` 依赖只在非 Mac 平台编译。
- **原生展开动画跟"减少动态效果"**：开着时不从胶囊长出 / 缩回，只淡入淡出（`winfx::animate_shape`）。

两边都有、只改后台的：
- Claude 额度连不上（不是被限频）时 1 分钟后就能重试，之前要等 10 分钟（合盖唤醒后马上开面板常遇到）。429 照旧 10 分钟。
- 检查更新按墙钟算（每 10 分钟看一眼离上次过了多久），Mac 睡眠时 `sleep` 不计时，合盖过夜的笔记本之前可能好几天不查。

要在真窗口里看的（自动测试做不到）：鼠标从胶囊移开后按钮收起、平台图标回来（面板开着、切到别的 App 后也一样）；从"应用程序"再打开一次 App 会打开面板；开"减少动态效果"后面板只淡入淡出；接一块缩放不同的外接屏，胶囊和面板在两块屏之间拖动、插拔后位置都对；在设置里存一次 DeepSeek key、重启后不弹钥匙串框。

### 改名 FullBar 后的 Mac 测试（81af9bc，2026-12-06）

合并 81af9bc 是快进，没有冲突。测试：`cargo test` 75 项（比 Windows 多的是 `fullscreen::mac` 里只在 Mac 上跑的 1 项，加上这次新加的 1 项），`npm test` 34 项，类型检查通过。之前报的前端 47 / 50 / 54 项，是 vitest 把子会话留在 `.claude/worktrees/` 下、已经合并过的旧副本也一起跑了，实际和 Windows 一样是 34 项，没有没提交的测试。

自动检查（系统 WebKit，和 App 同一个内核、同样的字体）：
- `states-check.js`：67 个情景都没有问题。
- `switch-check.js`：543 项、深浅两色、连点、减少动态效果，全部通过。
- 浅色抽看截图：平台页、四个平台的总览、DeepSeek 页、欢迎页、首次读取页，都正常。

对照 Windows 的交接逐项看：
1. **数据迁移**：开发版换成新标识后第一次启动，就把旧目录的 9 个文件复制到 `app.fullbar.desktop`。授权还在，不弹欢迎页，旧目录原样保留。（开发版实测，看的是文件）
2. **开机启动**：发现问题，已修。改名前开过开机启动的，旧的 `Usage Cockpit.plist` 还在、指向旧 App，新版按新名字找不到，设置里显示"没开"，登录时旧 App 还会被拉起来。现在 `lib.rs::migrate_legacy_autostart` 在启动时删掉本 App 旧版写的启动项（认的是启动的是 `.app` 里的 `usage-cockpit`）；当时开着，就按新名字开上。在 dmg 里运行时先不动。开发版不写启动项，要等装了新包再测。**Windows 上同样会遇到**：启动项按名字记，旧的 "Usage Cockpit" 还会留着。
3. **钥匙串**：Claude 登录信息和 DeepSeek key 都经 `/usr/bin/security` 读。条目信任的是 security 本身，不是 App，所以标识换了也不弹。例外：cabee31 之前用 keyring 存的 DeepSeek key，第一次读时会弹一次（来源是"security"），点"始终允许"后不再弹。（核对的代码；本机没存 DeepSeek key）
4. **"先移到应用程序"**：按路径判断（`/Volumes/`、`/AppTranslocation/`），和名字无关，FullBar.app 照常。（核对的代码）
5. **菜单栏模板图标**：新的 `tray-template.png` 是 36×36、纯黑加透明度，符合模板图的要求。（实机待看）
6. **首次读取进度**：要删掉账本才能触发全量补读，没测。
7. **检查更新**：取不到 `latest.json` 时按"没有更新"处理，不弹、不报错（核对的代码）。开发版不检查更新，要等装了新包再看。
8. **`:has()`**：`styles.css` 的老版本 WebKit 后备写法里加了一条。不认 `:has()` 时，让紧跟在 `.top` / `.grid4` 后面的第一条 `.rule.c` 用 `margin-top: auto`，成本和活动照样落在底部（上面那块不撑高）。认 `:has()` 的浏览器不走这条，Windows 不变。

面板高 624：`animate_shape` 按窗口当时的实际大小做遮罩，没写死高度。（核对的代码，实机待看）

### 装包实测（2026-12-06）

先装 CI 的包（81af9bc，Actions 里 Release 产物 `FullBar_0.1.0_universal.dmg`），再换成本机用 22c9f98 编的包，装在 `/Applications/FullBar.app`。

**Gatekeeper**
- CI 包是 universal（x86_64 + arm64），ad-hoc 签名，开了 hardened runtime，`codesign --verify` 通过。
- 带上下载时的隔离标记后，`spctl` 拒绝，`syspolicy_check` 给的原因是 "Adhoc Signed App"。签名是完整的，所以弹的是"无法验证"，不是"已损坏"。
- macOS 15 起，右键 → 打开已经绕不过去。打开方法只有两种：
  - 先双击一次（会被拦），再到"系统设置 → 隐私与安全性"最下面点"仍要打开"，输密码；
  - 或者 `xattr -dr com.apple.quarantine /Applications/FullBar.app`。
- 真的从浏览器下载、看系统弹窗这一步没做，怕打扰正在用电脑的人。

**装好以后（本机包 22c9f98）**
- 开机启动迁移：装之前，`~/Library/LaunchAgents/Usage Cockpit.plist` 还在、指向旧 App。新包从"应用程序"第一次启动后：
  - 旧的那一项删掉了；
  - 新建了 `FullBar.plist`，指向 `/Applications/FullBar.app/Contents/MacOS/usage-cockpit`，`RunAtLoad` 为 true，沿用了原来"开着"的选择。
- 数据：直接用 `app.fullbar.desktop` 里的数据，不弹欢迎页。
- 钥匙串：启动后 Claude 额度照常读到（3 条），没有弹授权框。
- 检查更新：开了 78 秒，屏幕上只有胶囊，没有报错、没有弹窗。
- 再打开一次 App（等于从程序坞或访达点它），会弹出面板。
- 面板 580×624：深色、浅色都截了图，毛玻璃正常。
- 菜单栏图标：浅色菜单栏上是黑色，清楚。
- 负载：70 秒里 CPU 0.0–1.1%，主进程内存约 24 MB。

**还要人亲手看的**
- 从浏览器下载 dmg 后的真实拦截弹窗和"仍要打开"。
- 深色菜单栏下的图标。
- 全屏时隐藏胶囊；鼠标移开后悬停恢复；减少动态效果。
- 展开、收回、换页动画顺不顺，第一帧是不是毛玻璃。
- 放一夜看内存。
- "先移到应用程序"：只在有新版本可更新时才出现，现在没有公开发布，测不了。
- 首次读取进度：要删账本才会出现。

### 装包后用户报的两个问题（2026-12-06）

**Codex 额度一直"待刷新"**
- 原因不在 FullBar 的读取。Codex 额度只来自本机会话日志：Codex 每次在这台电脑上回复，都把响应头里的额度写进 `~/.codex/sessions` 下的会话文件。
  - 用户报问题时，这台电脑上 11 月初以后没有新的会话文件，Codex 自己的线程库（`state_5.sqlite`、`thread_history_1.sqlite`）也从 11 月下旬起没再写过。用户发的那条消息没在这台电脑上留下本地记录。
  - 云端任务、ChatGPT 聊天、网页、手机、另一台电脑上的对话都是这样。账本里一直是 11 月初的额度，超过 12 小时就标"待刷新"，这是按设计。
- 实测：之后在这台电脑上新开了一个本地会话。新版 Codex 正在写的会话是没压缩的 `rollout-*.jsonl`，结束后才压缩成 `.zst`。装好的 FullBar 一分钟内就读到了，额度记录时间跟着更新。
- 改了提示：原来写"用一次 Codex 就会刷新"，在上面这种情况下是错的。现在写"在这台电脑上用一次 Codex 才会刷新"，另起一行"云端任务、网页、手机和别的电脑上用的这里看不到"（`view.ts` 的 `CODEX_REFRESH_HOW` / `CODEX_REFRESH_TIP`；总览卡用整句，平台页的额度来源提示里已有第二行，只加第一句）。
- 加了回归测试 `scan.rs::new_local_session_refreshes_stale_quota`：账本里是一个月前的额度（旧会话已压缩），新开一个没压缩的会话、回复一次，扫描后状态从 expired 变成 ok。
- 根治要换来源：读 Codex 的登录信息，查官方额度接口。要读凭据、要联网，等用户定。

**胶囊上触控板上下滑只能切一次**
- 原因：`lib/wheel.ts` 的 Mac 分支切一格后就锁住，要连续 200ms 没有滚轮事件才解锁。
  - 触控板松手后，惯性会一直发越来越小的事件，用力一扫能发两秒多。
  - 接着再扫一下时，手指一放上去系统就停掉惯性，马上接上新的一串，中间等不到 200ms 的空档，锁一直解不开。只有停手、等惯性完全结束再过 200ms，才能切下一格。
  - 鼠标滚轮一格一个事件，不受影响。
- 改法：切过 250ms 后，满足下面任一条就当成新的一下：
  - 事件反了方向；
  - 衰减到峰值一半以下以后，又明显变大（≥ 谷底 × 2 + 4）。惯性只减不增，尾巴里 1、2 像素的抖动也够不上这条线。
- "变大"要两样都满足：单个事件的增量，和按时间折算的速度（每 16ms 多少像素）。
  - 只看增量会被 WebKit 合并事件骗：页面忙时几帧合成一个事件，增量是几帧之和。
  - 只看速度会被挤在一起处理的事件骗：处理时的间隔被压短。
- 时间用事件自己的 `timeStamp`（`wheel.ts::wheelTime`）：WebKit 取的是系统产生事件的时间；取不到时退回 `performance.now()`。Windows 照旧用 `performance.now()`，Windows 分支一行没动。
- 鼠标：一格一格慢慢滚，每格切一次；快速连转一阵，切一格。和以前一样。
- 测试：
  - `wheel.test.ts` 加了 10 项：连扫三下（60Hz、120Hz）、惯性里往回扫、用力一扫、尾巴抖动、慢拖、合并事件、挤在一起处理、鼠标连转、`wheelTime`。
  - 参数扫描：力度每帧 6–150 像素、60 / 120Hz、间隔 0.3–1.6 秒；噪声、合并、挤在一起各随机 3000 次。没有多切。只在很轻（每帧 6–10 像素）或间隔只有 0.3 秒的连扫时会少切一格。
- 系统 WebKit 实测：用本机临时工具（不入库），把带手势阶段、惯性阶段和时间戳的合成系统滚轮事件直接交给 WKWebView，走 WebKit 真实的事件管道。
  - 旧代码：连扫三下只切 1 格，复现了问题。
  - 新代码：页面空闲、页面每 200ms 忙 80ms 两种情况，14 项全对。
  - 顺带确认：WebKit 的 `WheelEvent.timeStamp` 是系统事件的时间。页面忙时处理晚了 80ms，时间戳的间隔仍然是真实的。
  - 全情景检查（`scripts/states-check.js`）和改之前一样，没有问题。
- 要用户亲手看：
  - 触控板两指连续上下扫，一下一格，扫完马上再扫也能接着切；
  - 用力一扫只切一格；
  - 鼠标滚轮的手感不变。

### 全流程检查：空电脑上从仓库到能运行（2026-12-06，61455d4）

- 做法：从本机仓库干净克隆一份，`npm ci --offline`、cargo 离线编译（只用本机已有的缓存，不联网），只打 app 包。
- 结果：
  - 仓库里提交的文件够编出 App，没有漏文件。
  - `npx tauri build` 不加参数会在最后一步失败（缺更新签名私钥），加 `--config src-tauri/tauri.no-updater.conf.json` 就正常，见第 2 节。`release.yml` 没设私钥时已经自动这样做。
  - 新版 npm（11.21）默认不跑依赖的安装脚本，`npm ci` 会提示跳过了 esbuild、fsevents 的脚本，不影响编译。
  - 产物：ad-hoc 签名，bundle id `app.fullbar.desktop`，最低系统 11.0，19 MB（本机编的只有 arm64，发布版是 universal）。
- 还没测：仓库还是私有的、没有 Release，自动更新地址取不到。公开仓库和 Release 建好后，从公开仓库走一遍：下载 dmg、被拦下后打开、用空的用户目录第一次运行、自动更新。

### 手动"检查"更新（a6400d9，2026-12-06）

合并 a6400d9 是快进，没有冲突。

测试：
- `npm test` 44 项、`cargo test --lib` 77 项通过 7 项忽略、类型检查都通过。
- Rust 比 Windows 多的 1 项通过、1 项忽略，都在 `fullscreen::mac`。
- 直接 `npm test` 会显示 64 项，多的是 `.claude/worktrees/` 下的旧副本。

界面（系统 WebKit，示例数据）：
- 设置页"版本"一行：平时是"检查"+ 版本号，深色、浅色下都看得清，不抢眼。
- "检查中 / 已是最新 / 暂时无法检查"显示正常。
- "检查"和"暂时无法检查"的悬停提示都能显示。
- 点一下：先"检查中"，约 1 秒后"已是最新"，约 7 秒后回到"检查"。

真实请求（开发版）：
- 做法：用一段临时代码在启动 3 秒后调用 `check_update(app, true)`，即"检查"按钮走的那条路，每 0.1 秒记一次状态。临时代码测完已删。
- 换不同的 `plugins.updater.endpoints`（`tauri dev --config`）测了 6 种情况：

| 地址 | 结果 |
|---|---|
| 真实的 GitHub 地址（仓库私有，没有 Release） | 1.0 秒"暂时无法检查"，6 秒后回到"检查" |
| 连不上的内网地址 | 0.1 秒"暂时无法检查"（系统直接拒绝，不用等） |
| 不存在的域名（相当于断网） | 0.3 秒"暂时无法检查" |
| 本机服务器：收下连接但不回应 | **10.1 秒**"暂时无法检查"，时限生效 |
| 本机服务器：版本 0.1.0 | "已是最新"，6 秒后回到"检查" |
| 本机服务器：版本 9.9.9 | "有新版本"（开发版不在 dmg 里，所以不是"先移到应用程序"） |

- 整个过程没有弹窗、没有报错。

合并后的全量自动检查（系统 WebKit）：
- `states-check.js`：67 个情景都没有问题。
- `switch-check.js`：543 项，0 项有 ⚠。
- 触控板：真实事件管道（本机工具 `wkscroll`）14 项全对。
- 用脚本派发滚轮事件的检查（本机工具 `wheel-check.js`）16 项里 15 项对。
  - 不对的那 1 项是"事件用派发时的时间、主线程忙时挤在一起"这种合成情况下的连扫三下，合并前就是这样。
  - Mac 上 WebKit 给的是系统产生事件的时间（见上一节），实际不会走到这种情况。

没验：
- 在真实界面里用鼠标点"检查"。按钮到命令这一段只核对了代码：`checkUpdate` 调 `check_update_now`，命令已注册。
- 下载安装：要等有 Release。

### v0.1.0 新用户流程（公开仓库 + Release 的 dmg，2026-12-06）

用 Release 页面下载的 `FullBar_0.1.0_universal.dmg`（tag 指向的提交和私有仓库 a6400d9 内容一致），按新用户的路子走一遍。

**下载和安装包**
- 仓库页不登录能看，README 的图都能显示；Releases 里的 dmg 15 MB。
- dmg：universal（x86_64 + arm64），ad-hoc 签名 + hardened runtime，签名完整，最低系统 11.0。打开后左边 FullBar、右边"应用程序"快捷方式。

**第一次打开被拦（macOS 26）**
- 下载用 curl，再按 Safari 的格式打上隔离标记；拖进"应用程序"用 `ditto` 代替访达拖拽。对 Gatekeeper 是一样的。
- 弹窗：标题"未打开"FullBar""，正文"Apple 无法验证"FullBar"是否包含可能危害 Mac 安全或泄漏隐私的恶意软件。"，按钮"完成 / 移到废纸篓"。蓝色、默认的是"移到废纸篓"，按回车 App 就被删了。
- 弹窗没关之前，系统卡住这个 App 的每一次启动，包括已去掉隔离标记的副本：进程停在 `_dyld_start`，不出窗口。点"完成"后恢复。
- `xattr -dr com.apple.quarantine /Applications/FullBar.app` 第一次试时报 "Operation not permitted"，标记去不掉。当时拦截弹窗还开着。
  - 当时以为是"App 管理"保护。后来（见下一节）在同一个终端（Claude 的）和系统"终端"里，没打开过、被拦后点了"完成"、弹窗开着（含结束被拦进程）几种状态都复现不出来，同一条命令都能执行。原因不明。
- 先对 dmg 去标记，再打开 dmg 拖进去：不弹拦截，直接打开。README 现在写的是这个办法。
  ```bash
  xattr -d com.apple.quarantine ~/Downloads/FullBar_0.1.0_universal.dmg
  ```
- 没测"隐私与安全性 → 仍要打开"：要输密码。

**新用户第一次运行**
- 做法：`env -i HOME=<空目录> PATH=/usr/bin:/bin:/usr/sbin:/sbin` 启动，数据目录、各工具目录、开机启动项都落到空目录里。WebKit 缓存还在真实用户目录；钥匙串在假目录下找不到条目，正好等于没登录。
- 一个工具都没装：欢迎页四项都"未安装"、开关是灰的。同意后面板写"没有找到 Codex 数据"并给"重新扫描"，胶囊写"未找到数据"。
- 只有 Claude Code 目录、没登录、没有命令行：欢迎页只有 Claude Code 亮着，旁边写"未装命令行"。
- 欢迎页全部不同意：App 照常打开，页面写"Codex 未开启"并给"开启"。数据目录里只有 `settings.json`，没建账本。
- 四个工具都装了（真实用户目录，临时挪开 FullBar 的数据目录）：欢迎页认出装了的三个。第一次读取 3 秒出 Antigravity，10 秒出 Codex 额度，20 秒 Claude 读完，40 秒 Codex 读完。钥匙串没弹框。测完数据目录已还原。

**自动更新**
- `latest.json` 不登录能取到；darwin 的键都指向同一个 `.app.tar.gz`，签名和 `.sig` 文件一致。
- `api.github.com/…/releases/assets/<id>` 加 `Accept: application/octet-stream` 不登录能下载，sha256 和 Release 附件一致。更新插件 2.11.0 下载时带这个头。
- 用 `tauri.conf.json` 里的公钥离线验签：`.app.tar.gz` 通过，拿 dmg 冒充被拒。
- 开发版用临时代码调 `check_update(app, true)`（"检查"按钮那条路），向公开仓库真查：1.5 秒"已是最新"，约 6 秒后回到"检查"。临时代码已删。

**从 dmg 里直接打开**
- 能运行，胶囊出来，28 秒后还在。
- 开机启动项 `FullBar.plist` 没被改（修改时间、大小不变），仍指向 `/Applications`。

**卸载要删的**
- 数据目录、`~/Library/LaunchAgents/FullBar.plist`、钥匙串服务名 `usage-cockpit`。
- 还有系统 WebKit 为 App 建的两个目录：`~/Library/Caches/app.fullbar.desktop`、`~/Library/WebKit/app.fullbar.desktop`。

**发现的低优先级问题（没改）**
- `settings.json` 损坏、解析失败时，`load_settings` 返回默认值，`migrate_settings` 看到数据目录已存在，就当成老用户升级，把所有授权打开，不弹欢迎页。正常使用碰不到。建议解析失败时按新装处理。

**没验**
- "仍要打开"、Safari 真点下载、访达真拖拽（原因见上）。
- 菜单栏图标：这台菜单栏图标太多，新加的 FullBar 图标被挤到刘海后面，是系统行为。胶囊是主界面，不影响使用。
- 全屏时隐藏胶囊。
- 当时尚无可供 0.1.0 升级的版本。首次真实升级应从 0.1.0 验到 0.2.0。
- 在真实安装上卸载：只核对了路径和名字。

### 一行命令安装 install.sh（2026-12-06）

`curl -fsSL https://raw.githubusercontent.com/Gangtiedaguanzi/fullbar/main/install.sh | sh`。公开地址上的脚本和私有 main 663d750 一致。实测在系统自带的"终端"里跑，测试时每 0.5 秒记录一次屏幕上新出现的窗口。

**原脚本（663d750），v0.1.0，Apple 芯片 macOS 26**
| 情况 | 用时 | 结果 |
|---|---|---|
| "应用程序"里没有 FullBar | 4.7 秒 | 装好并打开 |
| FullBar 正在运行（dmg 装的那份） | 4.4 秒 | 旧进程退出，新进程启动 |
| 正在运行（命令装的那份），再跑一次 | 4.0 秒 | 同上 |
| 旧副本带隔离标记、没打开过 | 3.4 秒 | 替换成功，新的不带标记 |
| 旧副本被拦过一次、点了"完成" | 3.9 秒 | 替换成功 |
| 用 Rosetta 跑（`arch -x86_64` 跑 curl 和 sh） | 4.5 秒 | 装好并打开 |

- 全程没有系统弹窗：没有"无法验证"、没有钥匙串、没有自动化授权。`osascript -e 'tell application "FullBar" to quit'` 从"终端"和 Claude 的终端发都不弹"想要控制 FullBar"，FullBar 正常退出（会走 `RunEvent::Exit` 存设置）。
- 装好后：
  - `xattr -lr` 只有 `com.apple.provenance`，没有 `com.apple.quarantine`；
  - `codesign -dv`：adhoc + runtime，`--verify --deep --strict` 通过；
  - `spctl -a -vv`：rejected。这是 ad-hoc 签名的正常结果；没有隔离标记，打开时系统不做这项检查，所以不拦。
- 命令装的 App 和 dmg 里的逐个文件相同（`diff -rq`），签名也就一样。所以钥匙串、开机启动（`FullBar.plist` 指向 `/Applications/...`，装的过程中没被改）、"检查"更新的行为都和 dmg 安装一致。"检查"没在命令装的 App 界面里点过。
- Intel：App 的 x86_64 部分用 Rosetta 直接运行（`lsof` 里有 rosetta runtime），胶囊正常显示数据，30 秒后还在。没有 Intel 真机。
- 版本号：`sed` 那一句在 `/bin/sh`（bash 3.2 的 sh 模式）、`dash`、`zsh` 下都取到 0.1.0，压成一行的 JSON 也能取到。

**发现的问题和改法（install.sh）**
- 拦截弹窗开着时跑命令：如果用户先双击过 dmg 版、被拦，弹窗没关就跑命令，系统会扣住新装的 FullBar 的启动。
  - 新进程停在启动的第一步，一个库都没加载，不出窗口。点"完成"后这个进程被系统结束，要再打开一次 FullBar。原脚本这时照样说"已装好并运行"。
  - 不是每次都这样：被扣住的旧进程还在时，删掉旧副本，弹窗会自己消失，新的照常启动。
  - 改法：`open` 后最多等 5 秒，看 FullBar 是否真的启动了（`lsof` 里映射的文件不少于 3 个；被扣住的进程只有程序本身和 dyld 两个）。没启动就提示：点"完成"（不要点"移到废纸篓"），再从"应用程序"打开 FullBar。
  - 用"启动后立即挂起"的进程模拟了被扣住的情况，判断正确。
- "应用程序"不可写（非管理员）：原脚本先退出 FullBar、下载完，才在 `mv` 报一句 "Permission denied"。
  - 改法：一开始就检查，报"这个账户不能写入 /Applications，请用管理员账户运行，或请管理员安装"，什么都不动。不自动 sudo；用 sudo 运行直接拒绝，否则装出来的 App 归 root 所有，以后自己更新不了。
  - 用不可写的临时目录模拟过；没有真的建非管理员账户。
- 旧副本删不掉时：原脚本用 `rm -rf`，删到一半失败会留下半个 App。在可写但旧 App 目录不可改的模拟里，旧 App 被删成空壳。
  - 改法：先把旧副本整个挪到临时目录（同一个卷，改名是原子的）。挪不动就提示"在访达里把 FullBar 拖到废纸篓再运行"，旧的原样不动；新的放不进去就把旧的挪回来。
- 退出旧进程：只在 `pgrep -x usage-cockpit` 找到进程时才发 osascript，然后最多等 10 秒，等它真正退出；还在就 `pkill -x usage-cockpit`。原脚本固定只等 1 秒。
- 整个脚本包在 `main` 里，最后一行才调用。`curl | sh` 中途断网只下到半截时，什么都不会执行。

**新脚本复测**
- 在"终端"里：干净安装 3.9 秒；运行中更新 5.5 秒（等旧进程正常退出）；没有弹窗。
- 拦截弹窗开着时：用加启动检查之前的那一版跑过，替换成功，新进程被扣住，情况和上面一样。启动检查是之后加的，只用挂起进程模拟验证过。
- 离线模拟（本地文件 + 临时目录）：空目录、已有旧版、不可写、旧版挪不动，四种都对。

## 5. 规则

- 会话日志只取元数据（时间、模型、token 数、会话 id、工作目录），不读、不存、不显示对话正文和会话标题。
- 各 AI 工具的数据目录只读；App 只写自己的数据目录。
- 读取低频、限速（20 MB/s）、增量；不做硬件探测。
- 凭据只在内存里用：不存盘、不打日志、不显示。
