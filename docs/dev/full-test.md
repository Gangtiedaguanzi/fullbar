# 全量测试（Windows / macOS 通用）

发布前在每台机器上跑一遍。三部分：浏览器预览的全组合自动检查、按不同用户角色试用、真窗口检查（预览覆盖不到的）。全程用示例数据或本机自己的数据，测试记录里不要写真实项目名、路径、邮箱。

## 1. 全情景预览 + 自动检查（约 5 分钟）

```
npm run build
node scripts/build-preview.mjs <临时目录>/app.html
node scripts/build-states.mjs <临时目录>/app.html preview/m5-states.html
```

- 打开 `preview/m5-states.html`（双击，或用本地静态服务器）。左边 50 个情景分 9 组，点一下切换，↑ ↓ 也能切。
- 自定义组合：地址后加 `#q=` 和编码过的参数，例如 `#q=state%3Dplus%26claude%3Dpro%26agy%3Dmissing`；或在控制台执行 `loadQ("state=plus&claude=pro&agy=missing")`。参数说明见 `src/lib/mock.ts` 文件头和 `scripts/build-states.mjs` 里的情景表。
- 自动检查：把 `scripts/states-check.js` 整个粘进这个页面的浏览器控制台运行。它会检查：
  - 16 种"连 / 没连"组合：标签栏、总览卡、胶囊停在哪个平台、滚轮只在已连接的平台之间切、每一页有没有溢出或出界、要不要滚动；
  - 每个平台的每种状态：胶囊、平台页、总览卡三处的数字和状态词。
  - 输出里 `⚠` 后面是问题。上一次（Windows，12-06）全部通过；状态那组的输出要人工看三处说法是否一致。
- 浏览器窗口在后台时动画会被限速，数字可能停在弹簧动画中间帧，这不算问题。
- **换页过渡检查（每次改完页面布局必跑）**：同一个页面里再把 `scripts/switch-check.js` 粘进控制台运行（约 3–6 分钟）。它把 1–4 个平台、各档位、深浅两色下每两页之间的切换都走一遍，逐 10ms 判定有没有重影、整体变暗 / 过亮、稳定区块挪动或没对齐、新页首帧后又重排、残留旧页，再试连点和"减少动态效果"。全部 ✓ 才算过；规则、约定和阈值依据见 `docs/dev/page-transitions.md`。它是暂停动画后拨时间取样的，面板在后台也准，只有最后一行的渲染耗时在后台时不准。

## 2. 按用户角色试用（可交给 Claude 的子 agent，一个角色一个）

给每个 agent 的说明要包括：产品是什么（胶囊 + 面板，四个平台，界面只放标题 / 数字 / 状态词，解释在悬停提示里，没连的平台隐藏）、怎么打开预览（自己开一个标签页，不要动别人的标签页，结束时关掉）、可用参数、要它报告"问题清单（严重度、情景参数、现象、建议）+ 更好的方案"，只报亲自验证过的。

| 角色 | 重点参数 |
|---|---|
| 只用 Antigravity 免费档的学生 | `state=missing&claude=missing&ds=missing&agy=free`，再试 agy=off / error / unsupported；`welcome=1&tools=some` |
| Codex Plus + Claude Pro 的独立开发者 | `state=plus&claude=pro&agy=missing&ds=missing`，额度 out / soon / full，stale / expired / error，`heat=` 四种 |
| 只用 DeepSeek API | `state=missing&claude=missing&agy=missing&ds=keyonly`，ds=low / empty / nokey / usd |
| 四个全连的重度用户 | `state=huge&claude=huge&tasks=many`，`state=enterprise&claude=ultra&agy=ultra`，`folded=1` |
| 刚装好的新手 | `welcome=1&tools=all|some|mac|loggedin`，`boot=1`，`state=start&claude=scan&agy=scan&ds=scan`，全 missing，noauth |

## 3. 真窗口检查（预览覆盖不到）

两边都要看：

- 首次安装：欢迎页能出来；点"开始使用"后只出现本机真的装了的平台；没装任何工具时四个平台都显示、不留空页。
- 胶囊：拖到屏幕四边和角落再展开，面板不压胶囊、不出屏；多显示器、不同缩放（100% / 125% / 150% / 200%，Mac 上 Retina 和外接普通屏）；折叠、置顶、滚轮切平台（只切已连接的）、点圆环切 5h / 周。
- 长时间开着：放一夜，第二天额度、倒计时、"待刷新"（Codex 额度记录超过 12 小时）是否正确；CPU 基本为 0。
- 断网：只影响 Claude / DeepSeek 额度和余额，显示"暂时取不到"，联网后自动恢复。
- 开机启动开 / 关；退出后托盘图标消失；卸载后不留开机项。

Windows 另看：

- 面板毛玻璃（Win11 Acrylic；Win10 退回纯色半透明）；任务栏在左 / 右 / 上时胶囊的展开方向；高对比度模式；"减少动画"开着时没有卡住的动画。
- 换页手感（两边都看）：平台页之间、平台页 ↔ 总览 / 任务 / 设置来回点、连点，不闪、不叠影、不跳；任务很多时切到任务页不卡。
- 杀毒软件或 SmartScreen 的拦截提示（未签名安装包）。

macOS 另看（交给 Mac 上的 Claude 时，把这份文件和 `docs/dev/macos.md` 一起给它）：

- Apple Silicon 和 Intel 各一台；面板原生模糊（vibrancy）；ProMotion 屏上动画是否 120 帧、速度不变快。
- Claude 登录在钥匙串里：第一次读取时系统弹的授权框；拒绝后显示什么。
- 菜单栏刘海、全屏应用和多个桌面（Spaces）里胶囊是否还在最上层。
- 未签名 / 未公证时的 Gatekeeper 提示和打开方法。

把每台机器的结果按"问题清单 + 在哪个情景 / 哪台机器能看到"记下来，交回修补会话。
