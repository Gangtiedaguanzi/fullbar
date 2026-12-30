# 全量测试（Windows / macOS 通用）

发布前在每台机器上跑一遍。三部分：浏览器预览的全组合自动检查、按不同用户角色试用、真窗口检查（预览覆盖不到的）。全程用示例数据或本机自己的数据，测试记录里不要写真实项目名、路径、邮箱。

## 1. 全情景预览 + 自动检查

```
npm run build
node scripts/build-preview.mjs <临时目录>/app.html
node scripts/build-states.mjs <临时目录>/app.html preview/m5-states.html
```

- 打开 `preview/m5-states.html`。内置 76 个情景，点选或用方向键切换。
- 自定义组合：地址后加 `#q=` 和编码过的参数，例如 `#q=state%3Dplus%26claude%3Dpro%26agy%3Dmissing`；或在控制台执行 `loadQ("state=plus&claude=pro&agy=missing")`。参数说明见 `src/lib/mock.ts` 文件头和 `scripts/build-states.mjs` 里的情景表。
- 自动检查：把 `scripts/states-check.js` 整个粘进这个页面的浏览器控制台运行。它会检查：
  - 36 组授权布局和 256 种平台组合。检查八平台标签栏、总览、胶囊滚轮顺序、按钮可见性与滚动范围。
  - 79 个平台状态，核对胶囊、平台详情和总览的数字与状态词。
  - 记录输出中的 ⚠ 和对应参数。首次进入内页也要完成检查，不能用重复刷新掩盖加载问题。
- 在同一全情景页面按顺序单独运行 `scripts/partial-check.js`。一至五个平台共 218 种组合，分别在深浅两色下检查，再加 48 个智谱与 MiniMax 混用场景，共 484 项。检查悬浮胶囊、单平台直达、总览焦点、双周期、仅用量、仅订阅和过期状态。脚本返回每组的参数和告警。
- 浏览器窗口在后台时动画会被限速，数字可能停在弹簧动画中间帧，这不算问题。
- **换页过渡检查**。每次改布局后在同一页面运行 `scripts/switch-check.js`。八平台共 1,175 项，覆盖单平台和多平台、双主题、快速切换与减少动态效果。检查旧页残留、跳色、标签碰撞和布局位移。保持窗口前台，再以正常速度观察实际切换。规则见 [换页过渡](page-transitions.md)。

在项目根目录执行 `node src-tauri/tests/native-qa.mjs --build-only --workbuddy --agents` 可生成八平台隔离示例。只连两项订阅时，单独使用 `--build-only --plans-only`。两个选项都不读取真实账号，切换场景前先退出当前 QA。生产程序不能用作测试入口。

## 2. 按用户角色试用

按实际场景试用胶囊和八平台面板，记录系统、复现参数、预期和实际结果。请只使用示例数据和隔离目录。

| 角色 | 重点参数 |
|---|---|
| 只用 Antigravity 免费档的学生 | `state=missing&claude=missing&ds=missing&agy=free`，再试 agy=off / error / unsupported；`welcome=1&tools=some` |
| Codex Plus + Claude Pro 的独立开发者 | `state=plus&claude=pro&agy=missing&ds=missing`，额度 out / soon / full，stale / expired / error，`heat=` 四种 |
| 只用 DeepSeek API | `state=missing&claude=missing&agy=missing&ds=keyonly`，ds=low / empty / nokey / usd |
| 八平台用户 | `state=huge&claude=huge&grok=normal&workbuddy=normal&zcode=normal&minimax=normal&tasks=many`，搜索智谱或 MiniMax，核对各自的模型用量和未知成本 |
| 只查两项订阅 | `state=missing&claude=missing&agy=missing&ds=missing&zcode=plan&minimax=plan&tab=overview`。检查双周期，逐一断开到单家和空状态，再重连。不应出现本机任务或缓存。 |
| 只看缺价平台 | `state=missing&claude=missing&agy=missing&ds=missing&zcode=normal&minimax=normal&tab=overview`。今天和近 30 天的成本均应显示未知。再加 `workbuddy=normal` 复查。 |
| 刚装好的新手 | `welcome=1&tools=all|some|mac|loggedin`，`boot=1`，`state=start&claude=scan&agy=scan&ds=scan`，全 missing，noauth |

## 3. 真窗口检查（预览覆盖不到）

两边都要看：

- 首次安装和新增工具确认。检查授权列表独立滚动，主按钮可直接使用。检查未授权、未检测到工具、隐藏所有平台时仍能进入设置。切换显示不得改变既有授权。
- 胶囊：拖到屏幕四边和角落再展开，面板不压胶囊、不出屏；多显示器、不同缩放（100% / 125% / 150% / 200%，Mac 上 Retina 和外接普通屏）；折叠、置顶、滚轮切平台（只切已连接的）、点圆环切 5h / 周。
- 长时间开着：放一夜，第二天额度、倒计时、"待刷新"（Codex 额度记录超过 12 小时）是否正确；CPU 基本为 0。
- 断网时本机用量仍可查看。检查额度、余额、手动订阅查询和更新失败时的提示。旧额度显示未同步时应隐藏倒计时和预测。
- 开机启动开关、托盘恢复、退出、卸载。分别测试面板固定和胶囊置顶、1 分钟、5 分钟和从不收起。确认指针悬停、输入焦点、迅速关后重开不会沿用已过期的计时。

Windows 另看：

- 面板毛玻璃（Win11 Acrylic；Win10 退回纯色半透明）；任务栏在左 / 右 / 上时胶囊的展开方向；高对比度模式；"减少动画"开着时没有卡住的动画。
- 换页手感（两边都看）：平台页之间、平台页 ↔ 总览 / 任务 / 设置来回点、连点，不闪、不叠影、不跳；任务很多时切到任务页不卡。
- 杀毒软件或 SmartScreen 的拦截提示（未签名安装包）。

macOS 另测以下场景，详见 [macOS 说明](macos.md)。

- Apple Silicon 和 Intel 各一台；面板原生模糊（vibrancy）；ProMotion 屏上动画是否 120 帧、速度不变快。
- Claude 登录在钥匙串里：第一次读取时系统弹的授权框；拒绝后显示什么。
- 胶囊可见和隐藏时分别测系统原生全屏、无边框全屏、普通最大化和多桌面。菜单栏测百分比开关和刘海屏左右键，图标不可用时从访达重开。
- 未签名 / 未公证时的 Gatekeeper 提示和打开方法。

把每台机器的结果按"问题清单 + 在哪个情景 / 哪台机器能看到"记下来，交回修补会话。
