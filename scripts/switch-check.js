// 换页过渡自动检查：打开 preview/m5-states.html，把整个文件粘进浏览器控制台运行（或用 Claude 的 javascript 工具执行）。
// 每次改完页面布局都要跑（docs/dev/full-test.md 第 1 步、docs/dev/page-transitions.md）。
//
// 做法：点标签换页后立刻暂停面板里所有动画，再把动画逐个拨到 0、10、20 … ms，在每个时间点量各页各区块
// （区块的定义和 src/lib/morph.ts 一样：页的直接子元素，或标了 data-block 的元素）的位置和实际不透明度。
// 采样按动画时间轴。完整验收保持窗口可见，后台限速时不采信真实耗时，停止绘制会报超时。
//
// 判定（阈值依据见 docs/dev/page-transitions.md）：
//   重影   新旧两页的不同内容在同一块地方（重叠 ≥ 4×4px）同时都 > 12% 不透明。
//   透出   blend 块（活动日历）：新图下面不能还垫着看得见的旧图（新图的透明格子会把旧图透出来，卸旧页时又一下子消失）。
//   跳色   blend 块：第一帧新图每一格的颜色要和换页前旧图那一格一样（从旧颜色渐变过去，不先跳一下）。
//   亮度   以"区块面积 × 不透明度"近似整页亮度（8px 网格，叠在一起按 1-(1-a)(1-b) 算）：全程不低于换页前后较小的那个 − 3%、不高于较大的 + 3%。
//   稳定块 两页都有、位置相同的块：全程不动，覆盖度 ≥ 98%（不闪一下）。两页里同名块差 0.5–3px：报"没对齐"（布局该修）。
//   首帧   新页各块第一帧的内部排版和最后一致（不能先画一版再重排，例如图表先按默认宽度画一帧）。
//   收尾   动画播完后没有残留的旧页；新页各块不透明、没有残留的位移。
//   连点   换页途中再点：已经在屏上的块，位置和透明度不能跳；最后停在最后点的那页。
//   减少动态效果  加 still=1：不播任何换页动画，旧页当场卸掉。
//
// 可选参数（运行前在控制台设）：window.__switchCheck = { quick: true }（只跑两个情景、只深色）、{ themes: ["light"] }、{ only: [0, 2] }（情景序号）。
(async () => {
  const opt = window.__switchCheck || {};
  const D = () => document.getElementById("app").contentDocument;
  if (!window.fullBarChecks) throw Error("请先用当前的 build-states.mjs 重新生成全情景页");
  const { load, commit, settle, foreground } = window.fullBarChecks;

  // ---------- 区块（和 src/lib/morph.ts 的约定一致） ----------
  const nameOf = el => el.tagName.toLowerCase() + [...el.classList].map(c => "." + c).join("");
  const opacityOf = (el, stop) => { let op = 1; for (let e = el; e && e !== stop; e = e.parentElement) { const cs = getComputedStyle(e); if (cs.display === "none") return 0; op *= +cs.opacity; } return getComputedStyle(el).visibility === "hidden" ? 0 : op; };
  const blocksOf = page => {
    const out = [];
    const walk = (parent, path) => {
      const seen = new Map();
      for (const c of parent.children) {
        const named = c.dataset.block;
        if (!named && c.querySelector("[data-block]")) { walk(c, path + nameOf(c) + "/"); continue; }
        const base = named ?? path + nameOf(c);
        const k = seen.get(base) ?? 0; seen.set(base, k + 1);
        const r = c.getBoundingClientRect();
        if (r.width < 1 || r.height < 1) continue;
        out.push({ name: k ? `${base}#${k}` : base, el: c, r, op: opacityOf(c, page.parentElement), blend: c.dataset.swap === "blend" });
      }
    };
    walk(page, "");
    return out;
  };
  const geom = el => {
    const o = el.getBoundingClientRect();
    const hidden = e => { for (let x = e; x && x !== el; x = x.parentElement) if (x.getAttribute("aria-hidden") === "true") return true; return false; };
    const all = el.querySelectorAll("*"), parts = [`${Math.round(o.width)}x${Math.round(o.height)}`];
    for (let i = 0; i < all.length && i < 800; i++) {
      if (hidden(all[i])) continue;
      const r = all[i].getBoundingClientRect();
      parts.push(`${Math.round((r.left - o.left) * 2)},${Math.round((r.top - o.top) * 2)},${Math.round(r.width * 2)},${Math.round(r.height * 2)}`);
    }
    return parts.join(";");
  };
  const pages = () => [...D().querySelectorAll(".p-body > .page")];
  const cur = () => pages().find(p => !p.classList.contains("leave"));
  /** 此刻屏上的样子：每页每块的位置、实际不透明度 */
  const model = () => pages().flatMap(p => blocksOf(p).map(b => ({ ...b, page: p, old: p.classList.contains("leave") })));
  const overlap = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) >= 4 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) >= 4;
  const same = (a, b, t = 0.5) => Math.abs(a.left - b.left) <= t && Math.abs(a.top - b.top) <= t && Math.abs(a.width - b.width) <= t && Math.abs(a.height - b.height) <= t;
  /** 近似亮度：p-body 上 8px 网格，每格被哪些块盖住、各多不透明 */
  const ink = m => {
    const br = D().querySelector(".p-body").getBoundingClientRect();
    let sum = 0, n = 0;
    for (let y = br.top + 4; y < br.bottom; y += 8) for (let x = br.left + 4; x < br.right; x += 8) {
      let clear = 1;
      for (const b of m) if (b.op > 0.005 && x >= b.r.left && x < b.r.right && y >= b.r.top && y < b.r.bottom) clear *= 1 - Math.min(1, b.op);
      sum += 1 - clear; n++;
    }
    return sum / n;
  };
  const tabBtn = label => D().querySelector(`.tab[aria-label="${label}"]`);
  const tabs = () => [...D().querySelectorAll(".tab")].map(b => b.getAttribute("aria-label")).concat(["设置"]);
  const press = label => (label === "设置" ? D().querySelector('.icon-btn[aria-label="设置"]') : tabBtn(label)).click();
  const selected = () => (D().querySelector('.icon-btn[aria-label="设置"]')?.getAttribute("aria-pressed") === "true" ? "设置" : D().querySelector(".tab[aria-selected=true]")?.getAttribute("aria-label"));
  const switchTo = async label => { press(label); await commit("切到 " + label); };
  const goto = async label => { if (selected() !== label) { await switchTo(label); await settle(true); } };
  const inBody = a => { const t = a.effect?.target; return t && D().querySelector(".p-body")?.contains(t); };
  const endOf = a => { const t = a.effect.getComputedTiming(); return t.endTime; };
  // 收紧的标签栏中，文字的可见部分不得穿过右侧图标。测实际裁切后的右沿。
  const tabOverlap = () => {
    const tab = D().querySelector('.tab[aria-selected=true]');
    const label = tab?.querySelector(".tab-name");
    if (!label) return false;
    const next = tab.nextElementSibling?.querySelector(".pi") ?? D().querySelector(".p-actions");
    const clip = getComputedStyle(label).clipPath;
    const cut = clip.startsWith("inset(") ? parseFloat(clip.split(/\s+/)[1]) || 0 : 0;
    return label.getBoundingClientRect().right - cut > next.getBoundingClientRect().left + 0.5;
  };

  /** 一次换页：from → to，逐 10ms 取样 */
  const transition = async (from, to) => {
    const probs = [];
    await goto(from);
    const before = blocksOf(cur());
    const ink0 = ink(model());
    // blend 块换页前每个看得见的元素的颜色（按顺序）
    // 藏着的部分（aria-hidden，例如每天视图下的周柱）不算，和 morph 的配对一样；旧页整页带 aria-hidden，只看块以内的祖先
    const hiddenIn = (e, root) => { for (let x = e; x && x !== root; x = x.parentElement) if (x.getAttribute("aria-hidden") === "true") return true; return false; };
    const colors = el => [...el.querySelectorAll("*")].map(e => { const cs = getComputedStyle(e); return cs.visibility === "hidden" || hiddenIn(e, el) ? "" : cs.backgroundColor; });
    const tint0 = new Map(before.filter(b => b.blend).map(b => [b.name, colors(b.el)]));
    const t0 = performance.now();
    await switchTo(to);
    const renderMs = performance.now() - t0;
    const anims = D().getAnimations();
    anims.forEach(a => a.pause());
    const bodyAnims = anims.filter(inBody);
    const end = Math.max(0, ...bodyAnims.map(endOf));
    const newPage = cur();
    for (const t of [0, 40, 45, 48, 115, 195, 260]) {
      anims.forEach(a => { a.currentTime = Math.min(t, endOf(a)); });
      if (tabOverlap()) { probs.push(`标签文字与图标重叠 ${t}ms`); break; }
    }
    anims.forEach(a => { a.currentTime = 0; });
    for (const b of blocksOf(newPage).filter(x => x.blend && tint0.has(x.name))) {
      const was = tint0.get(b.name), now = colors(b.el);
      if (was.length !== now.length) continue; // 结构不同：直接换
      const diff = now.filter((c, i) => c !== was[i]).length;
      if (diff && before.find(x => x.name === b.name && same(x.r, b.r))) probs.push(`跳色 ${b.name} ${diff} 格第一帧不是旧颜色`);
    }
    // 首帧排版、稳定块、没对齐：新页按动画播完时的样子量（第一帧带着滑动的位移、柱子的旧高度）；这时 React 还没再渲染，首帧后重排照样查得出
    anims.forEach(a => { a.currentTime = endOf(a); });
    const after0 = blocksOf(newPage);
    const first = new Map(after0.map(b => [b.name, geom(b.el)]));
    anims.forEach(a => { a.currentTime = 0; });
    const stable = [], misaligned = [];
    for (const b of before) {
      const n = after0.find(x => x.name === b.name);
      if (!n) continue;
      if (same(b.r, n.r)) stable.push({ name: b.name, r: b.r });
      else if (same(b.r, n.r, 3)) misaligned.push(`${b.name} 差 ${Math.max(Math.abs(b.r.top - n.r.top), Math.abs(b.r.left - n.r.left), Math.abs(b.r.height - n.r.height)).toFixed(1)}px`);
    }
    let worstGhost = 0, ghostAt = "", inkMin = 1, inkMax = 0, stableBad = "", showThrough = "";
    const samples = [];
    for (let t = 0; t <= end + 10; t += 10) samples.push(t);
    let inkEnd = null;
    for (const t of samples) {
      anims.forEach(a => { a.currentTime = Math.min(t, endOf(a)); });
      const m = model();
      const olds = m.filter(b => b.old && b.op > 0.12), news = m.filter(b => !b.old && b.op > 0.12);
      for (const o of m.filter(b => b.old && b.op > 0.005)) for (const n of m.filter(b => !b.old && b.blend && b.op > 0.005)) {
        if (overlap(o.r, n.r) && !showThrough) showThrough = `${t}ms ${o.name}(${o.op.toFixed(2)}) 垫在 ${n.name} 下面`;
      }
      for (const o of olds) for (const n of news) {
        if (!overlap(o.r, n.r)) continue;
        if (same(o.r, n.r) && o.el.textContent === n.el.textContent && geom(o.el) === geom(n.el)) continue;
        const g = Math.min(o.op, n.op);
        if (g > worstGhost) { worstGhost = g; ghostAt = `${t}ms ${o.name}(${o.op.toFixed(2)}) × ${n.name}(${n.op.toFixed(2)})`; }
      }
      const k = ink(m);
      inkMin = Math.min(inkMin, k); inkMax = Math.max(inkMax, k); inkEnd = k;
      for (const s of stable) {
        const vis = m.filter(b => b.name === s.name && b.op > 0.005);
        const cover = 1 - vis.reduce((c, b) => c * (1 - Math.min(1, b.op)), 1);
        const moved = vis.find(b => !same(b.r, s.r));
        if (!stableBad && (cover < 0.98 || moved)) stableBad = `${t}ms ${s.name} ${moved ? "动了" : "覆盖 " + cover.toFixed(2)}`;
      }
    }
    if (worstGhost > 0) probs.push(`重影 ${ghostAt}`);
    if (showThrough) probs.push(`透出 ${showThrough}`);
    const lo = Math.min(ink0, inkEnd) - 0.03, hi = Math.max(ink0, inkEnd) + 0.03;
    if (inkMin < lo) probs.push(`变暗 最低 ${inkMin.toFixed(2)}（前 ${ink0.toFixed(2)} 后 ${inkEnd.toFixed(2)}）`);
    if (inkMax > hi) probs.push(`过亮 最高 ${inkMax.toFixed(2)}（前 ${ink0.toFixed(2)} 后 ${inkEnd.toFixed(2)}）`);
    if (stableBad) probs.push("稳定块 " + stableBad);
    if (misaligned.length) probs.push("没对齐 " + misaligned.join("、"));
    // 收尾
    await settle(true, anims);
    if (pages().length !== 1) probs.push(`残留旧页 ${pages().length - 1} 张`);
    if (selected() !== to) probs.push(`停在 ${selected()}`);
    for (const b of blocksOf(cur())) {
      const cs = getComputedStyle(b.el);
      if (b.op < 0.99) probs.push(`收尾后 ${b.name} 不透明度 ${b.op.toFixed(2)}`);
      if (cs.transform !== "none") probs.push(`收尾后 ${b.name} 有位移`);
      const g0 = first.get(b.name);
      if (g0 && g0 !== geom(b.el)) probs.push(`首帧后又重排 ${b.name}`);
    }
    return { probs, end, renderMs };
  };

  /** 连点：from → mid，播到 at ms 时再点 to */
  const rapid = async (from, mid, to, at = 40) => {
    const probs = [];
    await goto(from);
    await switchTo(mid);
    let anims = D().getAnimations(); anims.forEach(a => a.pause());
    anims.forEach(a => { a.currentTime = Math.min(at, endOf(a)); });
    const m1 = model().filter(b => b.op > 0.005);
    await switchTo(to);
    const fresh = D().getAnimations().filter(a => !anims.includes(a));
    fresh.forEach(a => { a.pause(); a.currentTime = 0; });
    if (tabOverlap()) probs.push("连点后标签文字与图标重叠");
    const m2 = model().filter(b => b.op > 0.005);
    // 还在屏上的同一个元素：位置、透明度不能跳
    for (const b of m2) {
      const was = m1.find(x => x.el === b.el);
      if (was && (!same(was.r, b.r, 1) || Math.abs(was.op - b.op) > 0.05)) probs.push(`跳变 ${b.name} ${was.op.toFixed(2)}→${b.op.toFixed(2)}${same(was.r, b.r, 1) ? "" : " 位置变了"}`);
    }
    // 新页里和上一页（播到一半的那页）同名同位置的块：从它眼下的透明度接着走，不跳到不透明
    const now = cur();
    for (const b of m2.filter(x => x.page === now)) {
      const was = m1.find(x => !x.old && x.name === b.name && same(x.r, b.r, 1));
      if (was && was.op < 0.99 && Math.abs(was.op - b.op) > 0.05) probs.push(`跳变 ${b.name} ${was.op.toFixed(2)}→${b.op.toFixed(2)}`);
    }
    await settle(true, [...anims, ...fresh]);
    if (pages().length !== 1) probs.push(`残留旧页 ${pages().length - 1} 张`);
    if (selected() !== to) probs.push(`停在 ${selected()}（应为 ${to}）`);
    return probs;
  };

  const SCEN = [
    ["四个都连 · Codex Plus / Claude Max 5x / Antigravity 免费 / DeepSeek", "state=plus&claude=max5x&agy=free&ds=normal"],
    ["四个都连 · Codex Pro / Claude 最高档 / Antigravity Ultra / DeepSeek 偏低", "state=normal&claude=ultra&agy=ultra&ds=low"],
    ["四个都连 · 企业版无额度 / 只有 5 小时 / 读取出错 / 只填 key", "state=enterprise&claude=session&agy=error&ds=keyonly"],
    ["三个 · Pro 20x / Claude Pro / Antigravity", "state=pro20x&claude=pro&agy=normal&ds=missing"],
    ["两个 · Codex Free / Claude 待刷新", "state=free&claude=expired&agy=missing&ds=missing"],
    ["一个 · 只连 Codex", "state=plus&claude=missing&agy=missing&ds=missing"],
    ["任务很多 · 两个平台", "state=plus&claude=pro&agy=missing&ds=missing&tasks=many"],
    ["五个平台 · Grok 用量 / 可滚动总览和设置", "state=normal&claude=normal&agy=normal&ds=normal&grok=normal&mac=1"],
    ["Antigravity 上次读数 · 未同步", "state=normal&claude=normal&agy=cached&ds=missing"],
    ["八个平台 · ZCode / MiniMax Code", "state=fiveh&claude=normal&agy=normal&ds=normal&grok=normal&workbuddy=normal&zcode=normal&minimax=normal&mac=1"],
    ["六个平台 · WorkBuddy / 国内订阅", "state=fiveh&claude=normal&agy=normal&ds=normal&grok=normal&workbuddy=normal&mac=1"],
  ];
  const themes = opt.themes ?? (opt.quick ? ["dark"] : ["dark", "light"]);
  const pick = opt.only ?? (opt.quick ? [0, 4] : SCEN.map((_, i) => i));
  const out = [];
  let n = 0, bad = 0, slowest = 0;
  for (const theme of themes) {
    for (const i of pick) {
      const [label, q] = SCEN[i];
      await load(`theme=${theme}&${q}&tab=overview&cap=codex`);
      const names = tabs();
      const lines = [];
      for (const a of names) for (const b of names) {
        if (a === b) continue;
        const r = await transition(a, b);
        n++;
        slowest = Math.max(slowest, r.renderMs);
        if (r.probs.length) { bad++; lines.push(`  ${a} → ${b}: ⚠ ${r.probs.join("; ")}`); }
      }
      // 连点：几组有代表性的（平台 → 平台 → 平台、平台 → 总览 → 平台、来回）
      const plats = names.filter(x => !["总览", "任务", "设置"].includes(x));
      const combos = [];
      if (plats.length >= 3) combos.push([plats[0], plats[1], plats[2]]);
      if (plats.length >= 2) combos.push([plats[0], plats[1], plats[0]]);
      if (names.includes("总览") && plats.length >= 2) combos.push([plats[0], "总览", plats[1]]);
      combos.push([plats[0], "任务", plats[0]]);
      for (const [x, y, z] of combos) for (const at of [20, 60, 120]) {
        const p = await rapid(x, y, z, at);
        n++;
        if (p.length) { bad++; lines.push(`  连点 ${x} → ${y} →(${at}ms) ${z}: ⚠ ${p.join("; ")}`); }
      }
      out.push(`[${theme === "light" ? "浅色" : "深色"}] ${label}（${names.length} 页）${lines.length ? "\n" + lines.join("\n") : " ✓"}`);
      // 跑的时候在控制台看 window.__switchPartial 就是已经跑完的部分
      window.__switchPartial = out.slice();
      console.log(out[out.length - 1]);
    }
  }
  // 减少动态效果
  {
    await load(`still=1&${SCEN[0][1]}&tab=overview&cap=codex`);
    const probs = [];
    for (const to of ["Codex", "Claude Code", "总览", "任务", "设置", "DeepSeek"]) {
      await switchTo(to);
      const a = D().getAnimations().filter(inBody).filter(x => x.playState === "running");
      if (a.length) probs.push(`${to} 有 ${a.length} 个动画`);
      await settle();
      if (pages().length !== 1) probs.push(`${to} 旧页没卸`);
    }
    n++;
    if (probs.length) bad++;
    out.push(`[减少动态效果] ${probs.length ? "⚠ " + probs.join("; ") : "✓"}`);
  }
  out.push(`共 ${n} 项，${bad} 项有 ⚠。点击到新页排好版最长 ${slowest.toFixed(0)}ms${foreground() ? "" : "（曾在后台，耗时不作依据）"}`);
  console.log(out.join("\n"));
  return out.join("\n");
})();
