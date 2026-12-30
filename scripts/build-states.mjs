// 全情景预览：把单文件应用（build-preview.mjs 的产物）嵌进一个带情景切换器的外壳页，输出仍是一个能双击打开的 HTML。
// 用法：npm run build && node scripts/build-preview.mjs <临时.html> && node scripts/build-states.mjs <临时.html> preview/m5-states.html
// 每个情景是一组示例参数（见 src/lib/mock.ts、src/lib/params.ts）；切换时用 srcdoc 重新载入应用，并先写入 window.__UC_Q。
import { readFileSync, writeFileSync } from "node:fs";

const [src, out = "preview/m5-states.html"] = process.argv.slice(2);
if (!src) throw new Error("用法：node scripts/build-states.mjs <单文件应用.html> [输出]");
const app = Buffer.from(readFileSync(src, "utf8"), "utf8").toString("base64");

/** [分组, [标签, 参数, 看什么]] */
const GROUPS = [
  ["0.2.1 · 国内客户端与订阅", [
    ["双订阅 · 无本机记录", "state=missing&claude=missing&agy=missing&ds=missing&zcode=plan&minimax=plan&tab=overview&cap=zcode", "两档余量分开显示，隐藏任务入口"],
    ["八平台总览", "workbuddy=normal&grok=normal&zcode=normal&minimax=normal&tab=overview", "两项订阅均为示例，记录分开计入"],
    ["智谱 ZCode", "zcode=normal&tab=zcode&cap=zcode", "本机用量、5 小时和本周"],
    ["MiniMax Code", "minimax=normal&tab=minimax&cap=minimax", "本机用量、5 小时和本周"],
    ["六平台总览", "workbuddy=normal&grok=normal&tab=overview&mac=1", "快切、胶囊和任务均可切换到 WorkBuddy"],
    ["额度分组与消耗", "workbuddy=normal&grok=normal&tab=agy&cap=agy", "胶囊仍用 Gemini，悬停百分比查看各窗口速度"],
    ["国内订阅", "workbuddy=normal&grok=normal&tab=settings", "点击 MiniMax 或智谱 GLM 的查询，只使用内置示例"],
    ["WorkBuddy", "workbuddy=normal&tab=workbuddy&cap=workbuddy", "本地用量与缓存命中率，不虚构余额"],
    ["任务与模型", "workbuddy=normal&tab=tasks", "搜索智谱、MiniMax，仅合计匹配模型"],
    ["新发现 WorkBuddy", "new=workbuddy", "默认不授权"],
  ]],
  ["1 · Codex 档位", [
    ["Plus：5 小时 + 每周", "state=plus&tab=codex&cap=codex", "胶囊点圆环切 5h / 周；面板主电池是本周，5 小时是细条"],
    ["Pro：只有每周", "state=normal&tab=codex&cap=codex", "只有一条额度，有积分"],
    ["Pro 20x", "state=pro20x&tab=codex&cap=codex", "只有每周，积分 5000"],
    ["Free", "state=free&tab=codex&cap=codex", "只有每周，没有积分"],
    ["企业版：没有额度窗口", "state=enterprise&tab=codex&cap=codex", "日志里没有 rate_limits"],
  ]],
  ["2 · Claude 档位", [
    ["最高档：没有 5 小时", "claude=ultra&tab=claude&cap=claude", "本周 + 两个模型周额度；胶囊不能切 5h"],
    ["Max 5x：5 小时 + 模型周额度", "claude=max5x&tab=claude&cap=claude", "三条额度"],
    ["Pro：5 小时 + 本周", "claude=pro&tab=claude&cap=claude", "两条额度"],
    ["只有 5 小时的档", "claude=session&tab=claude&cap=claude", "没有周额度时退回 5 小时当主额度"],
  ]],
  ["3 · 额度高低", [
    ["剩余很高（≈100%）", "state=full&claude=full&tab=overview&cap=codex", "绿色、充足"],
    ["偏紧（29%）", "state=low&tab=codex&cap=codex", "黄色、偏紧"],
    ["个位数（9%）", "state=critical&tab=codex&cap=codex", "红色、告急，胶囊圆环闪一下"],
    ["用完（0%）", "state=out&claude=out&tab=codex&cap=codex", "状态词：用完"],
    ["临近重置（几分钟）", "state=soon&claude=soon&tab=claude&cap=claude", "倒计时几分钟"],
    ["已过重置时间", "state=reset&tab=codex&cap=codex", "推断已重置、剩余 100%"],
  ]],
  ["4 · 活动日历", [
    ["26 周全满", "heat=full&tab=codex&cap=codex", "面板里切 每天 / 每周 / 累计"],
    ["只有最近几天", "heat=recent&tab=codex&cap=codex", "面板里切 每天 / 每周 / 累计"],
    ["完全没有记录", "heat=none&tab=codex&cap=codex", "账本今天才开始、今天 0 用量"],
    ["单日极端高峰", "heat=spike&tab=codex&cap=codex", "9 天前一天是平常的 120 倍"],
  ]],
  ["5 · 只连了 Codex 和 Claude", [
    ["总览", "agy=missing&ds=missing&tab=overview&cap=codex", "两张卡上下各占一整行（横向长条）；标签栏、胶囊滚轮只在 Codex 和 Claude 之间切"],
    ["任务", "agy=missing&ds=missing&tab=tasks&cap=codex", "筛选里只有已连接的平台"],
    ["Antigravity 页", "agy=missing&ds=missing&tab=agy&cap=agy", "正停在没连的页时标签留着；胶囊换成已连接的平台"],
    ["DeepSeek 页", "agy=missing&ds=missing&tab=ds&cap=ds", "同上"],
    ["另两个是没授权（设置里关了）", "agy=noauth&ds=noauth&tab=overview&cap=codex", "没授权的平台也不显示"],
  ]],
  ["6 · 刚装好 / 只连一个", [
    ["刚装好：欢迎页", "welcome=1&tools=some&cap=codex", "首次启动"],
    ["欢迎页 · 六平台", "welcome=1&tools=all&grok=normal&workbuddy=normal&mac=1", "授权列表可滚动，底部按钮完整"],
    ["确认权限 · DeepSeek", "new=ds&tools=all&mac=1", "含 Harness 子行和两个操作按钮"],
    ["一个平台都没连", "state=missing&claude=missing&agy=missing&ds=missing&tasks=empty&tab=overview&cap=codex", "一个都没连时全部显示，不留空页"],
    ["只连了 Codex", "claude=missing&agy=missing&ds=missing&tab=overview&cap=codex", "总览只有一张卡，占满一行；滚轮不切换"],
    ["只连 Antigravity、不指定打开哪页", "state=missing&claude=missing&ds=missing&agy=free", "面板先按上次的平台（默认 Codex）建好，数据到了发现没连，换到 Antigravity；不应停在\u201c没有找到 Codex 数据\u201d"],
    ["四个都连：标签栏放不下", "state=normal&claude=normal&agy=normal&ds=normal&tab=agy", "Claude Code 缩成 Claude，右上角四个按钮都在面板里"],
  ]],
  ["7 · 中间状态", [
    ["启动中（后台还没回应）", "boot=1&tab=codex&cap=codex", "胶囊和面板在拿到第一份数据之前"],
    ["刚启动（首次安装、第一轮还没开始）", "state=start&claude=scan&agy=scan&ds=scan&tab=codex&cap=codex", "之前会闪一下\"没有找到 Codex 数据\"，现在是读取中"],
    ["首次读取中", "state=scan&claude=scan&agy=scan&ds=scan&tab=codex&cap=codex", "账本还没建好、额度正在取。Codex 按文件数给进度（累计格、胶囊「读取中 17%」）；Antigravity、DeepSeek 没有进度，只说读取中"],
    ["Claude 首次全量补读（42%）", "claude=backfill&read=42&tab=claude&cap=claude", "额度照常；今天、近 30 天先出数，累计格「读取中 42%」；任务「读取中」。read=0..99 改进度"],
    ["首次读取：总览和任务", "state=scan&claude=backfill&read=42&tab=overview&cap=codex", "Codex 卡「读取中 17%」；Claude 有额度照常显示；任务页悬停提示里「Claude 正在读取 42%」"],
    ["Claude 未登录", "claude=login&tab=claude&cap=claude", "状态词：未登录"],
    ["Claude 登录过期", "claude=expired&tab=claude&cap=claude", "状态词：待刷新，照旧显示旧额度"],
    ["Codex 待刷新（记录超 12 小时）", "state=stale&tab=codex&cap=codex", "状态词：待刷新"],
    ["读取出错", "claude=error&agy=error&tab=claude&cap=claude", "Claude 保留上次额度；Antigravity 没有额度"],
    ["DeepSeek 没填 key", "ds=nokey&tab=ds&cap=ds", "状态词：未设置"],
    ["DeepSeek 余额很低", "ds=low&tab=ds&cap=ds", "¥0.42，状态词：偏低（黄）"],
    ["DeepSeek 余额 0", "ds=empty&tab=ds&cap=ds", "¥0，状态词：用完（红）"],
  ]],
  ["8 · 极端数字", [
    ["Codex：上百亿 token、上万美元", "state=huge&claude=huge&tasks=many&tab=codex&cap=codex", "长档位名、长模型名、大积分"],
    ["Claude：上百亿 token", "state=huge&claude=huge&tasks=many&tab=claude&cap=claude", "长档位名、长模型名"],
    ["总览：极端数字", "state=huge&claude=huge&tasks=many&tab=overview&cap=codex", "上万亿 token 用「万亿」"],
    ["任务很多", "state=huge&claude=huge&tasks=many&tab=tasks&cap=codex", "800 多个任务、长项目名"],
    ["任务为 0", "tasks=empty&tab=tasks&cap=codex", "空的任务页"],
  ]],
  // 不给 cap：胶囊自己挑第一个已连接的平台
  ["9 · 不同用户的组合", [
    ["只有 Antigravity（免费档）", "state=missing&claude=missing&ds=missing&agy=free&tab=overview", "只连一个：标签栏、胶囊、总览只剩它"],
    ["只有 DeepSeek API key", "state=missing&claude=missing&agy=missing&ds=keyonly&tab=overview", "没装 Harness，本机没记录，只有余额"],
    ["只有 Claude（Pro）", "state=missing&claude=pro&agy=missing&ds=missing&tab=claude", ""],
    ["Codex Plus + Claude Pro", "state=plus&claude=pro&agy=missing&ds=missing&tab=overview", "最常见的两个"],
    ["Claude Max + Antigravity Ultra", "state=missing&claude=max5x&agy=ultra&ds=missing&tab=overview", ""],
    ["Codex Free + DeepSeek 余额低", "state=free&claude=missing&agy=missing&ds=low&tab=overview", ""],
    ["三个（没有 DeepSeek）", "state=normal&claude=ultra&agy=normal&ds=missing&tab=overview", "总览三张卡"],
    ["四个都连、各有状况", "state=stale&claude=expired&agy=off&ds=nokey&tab=overview", "待刷新、未运行、未设置同时出现"],
    ["Antigravity 隔夜未启动", "agy=cached&tab=agy&cap=agy", "本周 69%，5 小时 88%。标未同步，悬停显示上次读取时间，不推算重置"],
  ]],
  // 胶囊放在一个 236 宽、和真窗口一样的盒子里；鼠标移到胶囊上点右侧的折叠按钮，再点圆点展开
  ["10 · 胶囊折叠成圆点", [
    ["不贴右边：圆环原地，向左收", "state=plus&cap=codex&tab=codex", "悬停胶囊点折叠；再点圆点从原处向右长开"],
    ["贴在屏幕右边：向右收", "state=plus&cap=codex&tab=codex&side=r", "圆点留在右边，展开时向左长"],
    ["已经是圆点", "state=plus&cap=codex&folded=1", "点圆点展开"],
  ]],
  // 换页过渡（src/lib/morph.ts、docs/dev/page-transitions.md）：在面板里来回点标签看；上面"慢放"放慢 5 倍
  ["11 · 换页过渡", [
    ["四个平台、各档位不同", "state=plus&claude=max5x&agy=free&ds=normal&tab=codex&cap=codex", "平台页之间：成本、活动、三格用量原地不动只换数字，活动日历颜色渐变"],
    ["额度条数差得多", "state=normal&claude=ultra&agy=error&ds=low&tab=codex&cap=codex", "一条 ↔ 三条 ↔ 没有额度 ↔ 余额"],
    ["总览 ↔ 平台页", "state=pro20x&claude=pro&agy=normal&ds=missing&tab=overview&cap=codex", "上半部分直接换，成本、活动不动"],
    ["两个平台", "state=free&claude=expired&agy=missing&ds=missing&tab=overview&cap=codex", "总览两条长条 ↔ 平台页"],
    ["任务很多", "state=plus&claude=pro&agy=missing&ds=missing&tasks=many&tab=tasks&cap=codex", "任务页 ↔ 平台页不卡"],
    ["只连 Codex", "state=plus&claude=missing&agy=missing&ds=missing&tab=codex&cap=codex", "Codex ↔ 任务 ↔ 设置"],
  ]],
];

const html = `<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>全情景预览</title>
<style>
  :root { color-scheme: dark; --bg: #0c0c14; --side: #13131d; --ink: rgba(255,255,255,.92); --ink2: rgba(255,255,255,.6); --ink3: rgba(255,255,255,.38); --hair: rgba(255,255,255,.08); --on: rgba(120,140,255,.22); }
  * { box-sizing: border-box; }
  html, body { margin: 0; height: 100%; background: var(--bg); color: var(--ink); font: 13px/1.45 -apple-system, "Segoe UI", "Microsoft YaHei UI", sans-serif; }
  body { display: flex; overflow: hidden; }
  aside { width: 268px; flex: none; height: 100%; overflow-y: auto; background: var(--side); border-right: 1px solid var(--hair); padding: 14px 10px 24px; }
  aside h1 { font-size: 14px; margin: 0 6px 2px; font-weight: 600; }
  aside .hint { margin: 0 6px 10px; color: var(--ink3); font-size: 11.5px; }
  aside h2 { font-size: 11.5px; font-weight: 600; color: var(--ink2); margin: 14px 6px 4px; letter-spacing: .02em; }
  aside button { display: block; width: 100%; text-align: left; background: none; border: 0; color: var(--ink); font: inherit; padding: 5px 8px; border-radius: 7px; cursor: pointer; }
  aside button:hover { background: rgba(255,255,255,.05); }
  aside button[aria-current="true"] { background: var(--on); }
  main { flex: 1; min-width: 0; display: flex; flex-direction: column; align-items: center; padding: 10px 12px 0; }
  .bar { width: 100%; max-width: 900px; display: flex; gap: 10px; align-items: baseline; padding: 2px 4px 8px; }
  .bar b { font-weight: 600; }
  .bar span { color: var(--ink2); }
  .bar button[aria-pressed="true"] { outline: 1.5px solid var(--ink2); }
  .bar button { flex: none; border: 0; background: var(--on); color: var(--ink); font: inherit; font-size: 12px; padding: 3px 10px; border-radius: 6px; cursor: pointer; }
  .bar code { margin-left: auto; color: var(--ink3); font-size: 11px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 45%; }
  .stage { flex: 1; width: 100%; display: flex; justify-content: center; overflow: hidden; }
  .frame { width: 640px; height: 840px; transform-origin: top center; border-radius: 14px; overflow: hidden; border: 1px solid var(--hair); flex: none; }
  iframe { width: 100%; height: 100%; border: 0; display: block; }
  @media (max-width: 760px) { body { flex-direction: column; overflow: auto; } aside { width: 100%; height: auto; max-height: 40vh; } }
</style>
</head>
<body>
<aside>
  <h1>全情景预览</h1>
  <p class="hint">点一下换情景；↑ ↓ 键也能换。面板里各页照常可点。</p>
  <nav id="list"></nav>
</aside>
<main>
  <div class="bar"><b id="name"></b><span id="what"></span><code id="q"></code><button id="slow" title="换页过渡放慢 5 倍（S 键）">慢放</button><button id="theme" title="T 键也能切">深色</button></div>
  <div class="stage"><div class="frame" id="frame"><iframe id="app" title="应用"></iframe></div></div>
</main>
<script id="app-b64" type="application/octet-stream">${app}</script>
<script>
  const GROUPS = ${JSON.stringify(GROUPS)};
  const bytes = Uint8Array.from(atob(document.getElementById("app-b64").textContent), c => c.charCodeAt(0));
  const APP = new TextDecoder().decode(bytes);
  const list = document.getElementById("list"), frame = document.getElementById("frame"), iframe = document.getElementById("app");
  const items = [];
  for (const [g, rows] of GROUPS) {
    const h = document.createElement("h2"); h.textContent = g; list.appendChild(h);
    for (const [label, q, what] of rows) {
      const b = document.createElement("button");
      b.textContent = label;
      const i = items.length;
      b.onclick = () => show(i);
      list.appendChild(b);
      items.push({ g, label, q, what, b });
    }
  }
  let cur = -1;
  // 每个 iframe 用自己的内存 localStorage：情景之间、多个标签页之间互不影响（胶囊平台存在 localStorage 里）
  const SHIM = '(function(){var m={};var s={getItem:function(k){return Object.prototype.hasOwnProperty.call(m,k)?m[k]:null},setItem:function(k,v){m[k]=String(v)},removeItem:function(k){delete m[k]},clear:function(){m={}},key:function(i){return Object.keys(m)[i]||null},get length(){return Object.keys(m).length}};try{Object.defineProperty(window,"localStorage",{value:s,configurable:true})}catch(e){}})();';
  /** 按任意参数载入应用（自动测试、角色试用用）：loadQ("state=plus&claude=pro&tab=overview") */
  // 深色 / 浅色：每个情景都能两种主题各看一遍（按钮或 T 键；记在外壳页的 localStorage 里）
  let THEME = "dark", lastQ = "";
  try { THEME = localStorage.getItem("uc.states.theme") || "dark"; } catch {}
  const themeBtn = document.getElementById("theme");
  const paintBtn = () => { themeBtn.textContent = THEME === "light" ? "浅色" : "深色"; };
  function setTheme(t) { THEME = t; try { localStorage.setItem("uc.states.theme", t); } catch {} paintBtn(); loadQ(lastQ); }
  themeBtn.onclick = () => setTheme(THEME === "light" ? "dark" : "light");
  paintBtn();
  window.setTheme = setTheme;
  // 慢放：只在这个页面里加参数 slow=5，不记住
  let SLOW = false;
  const slowBtn = document.getElementById("slow");
  slowBtn.onclick = () => { SLOW = !SLOW; slowBtn.setAttribute("aria-pressed", SLOW); loadQ(lastQ); };
  function loadQ(q) {
    lastQ = q;
    const extra = SLOW ? "&slow=5" : "";
    iframe.srcdoc = APP.replace("<head>", "<head><script>" + SHIM + "window.__UC_Q=" + JSON.stringify(q + "&theme=" + THEME + extra) + "<\\/script>");
  }
  window.loadQ = loadQ;
  ${readFileSync(new URL("./check-ready.js", import.meta.url), "utf8")}
  function show(i) {
    i = (i + items.length) % items.length;
    if (cur >= 0) items[cur].b.removeAttribute("aria-current");
    cur = i;
    const it = items[i];
    it.b.setAttribute("aria-current", "true");
    it.b.scrollIntoView({ block: "nearest" });
    document.getElementById("name").textContent = it.label;
    document.getElementById("what").textContent = it.what;
    document.getElementById("q").textContent = "?" + it.q;
    loadQ(it.q);
    try { history.replaceState(null, "", "#" + i); } catch {}
  }
  function fit() {
    const stage = frame.parentElement.getBoundingClientRect();
    const s = Math.min(1, (stage.height - 8) / 840, (stage.width - 8) / 640);
    frame.style.transform = "scale(" + s + ")";
  }
  addEventListener("resize", fit);
  addEventListener("keydown", e => {
    if (e.key === "ArrowDown") { e.preventDefault(); show(cur + 1); }
    if (e.key === "ArrowUp") { e.preventDefault(); show(cur - 1); }
    if (e.key === "t" || e.key === "T") setTheme(THEME === "light" ? "dark" : "light");
    if (e.key === "s" || e.key === "S") slowBtn.click();
  });
  fit();
  // 地址 #12 打开第 12 个情景；#q=state%3Dplus%26tab%3Dcodex 按自定义参数打开
  if (location.hash.startsWith("#q=")) {
    const q = decodeURIComponent(location.hash.slice(3));
    document.getElementById("name").textContent = "自定义";
    document.getElementById("q").textContent = "?" + q;
    loadQ(q);
  } else show(Number(location.hash.slice(1)) || 0);
</script>
</body>
</html>
`;
writeFileSync(out, html);
console.log(`已写入 ${out}（${(html.length / 1024).toFixed(0)} KB，${GROUPS.reduce((a, g) => a + g[1].length, 0)} 个情景）`);
