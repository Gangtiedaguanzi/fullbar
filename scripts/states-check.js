// 全组合自动检查：在 preview/m5-states.html 打开后，把整个文件粘进浏览器控制台运行（或用 Claude 的 javascript 工具执行）。
// ① 授权页布局；② 八个平台的 256 种组合；③ 每个平台的每种状态。只用示例数据，⚠ 标出问题。
(async () => {
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const D = () => document.getElementById("app").contentDocument;
  if (!window.fullBarChecks) throw Error("请先用当前的 build-states.mjs 重新生成全情景页");
  const { load, commit, settle, foreground } = window.fullBarChecks;
  const page = d => [...d.querySelectorAll(".page:not(.leave)")].pop();
  const NAME = { codex: "Codex", claude: "Claude Code", agy: "Antigravity", ds: "DeepSeek", grok: "Grok Build", workbuddy: "WorkBuddy", zcode: "智谱 ZCode", minimax: "MiniMax Code" };
  const KEY = { codex: "state", claude: "claude", agy: "agy", ds: "ds", grok: "grok", workbuddy: "workbuddy", zcode: "zcode", minimax: "minimax" };
  const IDS = Object.keys(KEY);

  /** 一页里的问题：坏文字、没省略号的溢出、截断了但悬停里没有全文、出了面板、需要滚动（任务页除外） */
  const checks = (d, name) => {
    const issues = [];
    const p = page(d);
    if (!p) return ["无页面"];
    const t = p.innerText;
    const bad = t.match(/.{0,16}(undefined|NaN|\bnull\b|\[object|Infinity).{0,8}/);
    if (bad) issues.push("坏文字:" + bad[0]);
    const pr = d.querySelector(".panel")?.getBoundingClientRect();
    for (const el of p.querySelectorAll("*")) {
      const own = [...el.childNodes].some(n => n.nodeType === 3 && n.textContent.trim());
      // .ml 月份标签、.t-cost 的"部分价格未知"圆点是有意伸出去的
      if (!own || el.classList.contains("ml") || el.classList.contains("t-cost")) continue;
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden" || +cs.opacity === 0 || el.closest("[aria-hidden=true]")) continue;
      if (el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0) {
        const tip = el.closest("[data-tip]")?.dataset.tip || "";
        if (cs.textOverflow !== "ellipsis") issues.push("溢出:" + el.className + ":" + el.innerText.slice(0, 24));
        else if (!tip.includes(el.innerText.trim().slice(0, 12))) issues.push("截断无全文:" + el.className + ":" + el.innerText.slice(0, 24));
      }
      const r = el.getBoundingClientRect();
      if (pr && r.width > 0 && (r.right > pr.right + 1 || r.left < pr.left - 1)) issues.push("出界:" + el.className + ":" + el.innerText.slice(0, 20));
    }
    if (name !== "任务" && p.scrollHeight > p.clientHeight + 1) issues.push(`需滚动 ${p.scrollHeight}/${p.clientHeight}`);
    return issues;
  };
  const tabsOf = d => [...d.querySelectorAll(".tab")].map(b => b.getAttribute("aria-label"));
  const cards = d => [...(page(d)?.querySelectorAll(".overview-switch .pc") ?? [])].map(p => p.getAttribute("aria-label"));
  const wheel = async d => {
    const c = d.querySelector(".capsule");
    const seen = [c.dataset.platform];
    for (let k = 1; k < IDS.length; k++) { c.dispatchEvent(new d.defaultView.WheelEvent("wheel", { deltaY: 120, bubbles: true })); await sleep(350); seen.push(c.dataset.platform); }
    return seen;
  };
  const capText = d => {
    const c = d.querySelector(".capsule");
    const last = sel => [...c.querySelectorAll(sel)].pop()?.innerText.trim();
    return `${c.dataset.platform}/${c.dataset.level} ${last(".cap-pct > *") ?? ""} · ${last(".cap-sub > *") ?? ""}`;
  };
  const out = [];

  // 首屏不滚动就能操作，逐行滚动时操作区不动，最后一项也能点到。
  const six = "tools=all&grok=normal&workbuddy=normal";
  const eight = six + "&zcode=normal&minimax=normal";
  for (const theme of ["light", "dark"]) for (const mac of [0, 1]) for (const spec of [
    "welcome=1&tools=all", "welcome=1&tools=some", "welcome=1&" + six,
    "welcome=1&" + eight, "new=zcode&" + eight, "new=minimax&" + eight,
    "new=ds&" + six, "new=workbuddy&" + six, "new=codex&tools=some",
  ]) {
    const query = `theme=${theme}&${mac ? "mac=1&" : ""}${spec}`;
    await load(query);
    const d = D(), p = page(d), review = spec.startsWith("new=");
    const problems = checks(d, "授权");
    const rows = [...p.querySelectorAll(".welcome .cl-row")];
    const buttons = [...p.querySelectorAll(".welcome .pill-btn,.welcome .cta")];
    const visible = el => {
      const r = el.getBoundingClientRect(), b = p.getBoundingClientRect();
      return r.top >= b.top && r.bottom <= b.bottom && r.height > 0 &&
        [r.top + 2, r.bottom - 2].every(y => el.contains(d.elementFromPoint(r.left + r.width / 2, y)));
    };
    const tops = buttons.map(b => b.getBoundingClientRect().top);
    const checkButtons = () => buttons.every((b, i) => visible(b) && b.offsetHeight >= 40 && b.getBoundingClientRect().top === tops[i]);
    if (buttons.length !== (review ? 2 : 1) || !checkButtons()) problems.push("首屏操作区被遮挡");
    const harness = spec.startsWith("new=ds") || (!review && !spec.includes("tools=some"));
    if (!!p.querySelector(".cl-row.sub") !== harness || rows.length !== (review ? 1 : IDS.length + 2) + Number(harness)) problems.push("授权行缺失");
    for (const row of rows) {
      row.scrollIntoView({ block: "nearest" });
      const controls = row.querySelectorAll(".sw,.cl-name");
      if (![...controls].every(visible) || row.offsetHeight < (row.classList.contains("sub") ? 36 : 44)) problems.push("不可访问 " + row.innerText);
      if (!checkButtons() || p.scrollTop) { problems.push("操作区跟着滚动"); break; }
    }
    out.push(`授权 ${query} ${problems.length ? "⚠ " + problems.join(" / ") : "✓"}`);
  }
  if (window.__welcomeOnly) return out.join("\n");

  // ② 包括零平台在内的所有连接组合
  const REP = { codex: "state=plus", claude: "claude=normal", agy: "agy=normal", ds: "ds=normal", grok: "grok=normal", workbuddy: "workbuddy=normal", zcode: "zcode=normal", minimax: "minimax=normal" };
  for (let m = 0; m < 2 ** IDS.length; m++) {
    const on = IDS.filter((_, i) => m & (1 << i));
    await load(IDS.map(id => (on.includes(id) ? REP[id] : `${KEY[id]}=missing`)).join("&") + "&tab=overview" + (on.length ? "" : "&tasks=empty"));
    const d = D();
    const probs = [];
    const tabs = tabsOf(d).filter(t => t !== "总览" && t !== "任务");
    if (tabs.join() !== on.map(i => NAME[i]).join()) probs.push("标签不符:" + tabs.join());
    // 只连一个：不显示总览、直接进平台页；都没连：总览是一张引导，不是卡片
    if (on.length === 1 && tabsOf(d).includes("总览")) probs.push("只连一个还显示总览");
    if (on.length === 0 && !page(d)?.innerText.includes("还没有已连接的平台")) probs.push("都没连时没有引导");
    if (on.length > 1) {
      const picks = [...page(d).querySelectorAll(".overview-switch .pc")];
      if (picks.map(b => b.dataset.platform).join() !== on.join()) probs.push("快切平台不符");
      const cap = d.querySelector(".capsule").dataset.platform;
      const cost = page(d).querySelector(".cost")?.innerText;
      for (const b of picks) {
        b.click();
        await commit("总览快切");
        const id = b.dataset.platform;
        if (b.getAttribute("aria-pressed") !== "true" || page(d).querySelector(".spotlight")?.dataset.focus !== id) probs.push("焦点不符 " + id);
        if (d.querySelector(".capsule").dataset.platform !== cap || page(d).querySelector(".cost")?.innerText !== cost) probs.push("快切改变了胶囊或汇总 " + id);
      }
      await settle();
      if (page(d).querySelectorAll(".overview-number > span").length !== 1) probs.push("残留旧读数");
    }
    const available = on.length ? on : ["overview"];
    if (!available.includes(d.querySelector(".capsule").dataset.platform)) probs.push("胶囊停在没连的平台");
    const w = await wheel(d);
    if (w.some(p => !available.includes(p))) probs.push("滚轮到了没连的平台:" + w.join("→"));
    if (on.length > 1 && new Set(w).size < on.length) probs.push("滚轮没走遍:" + w.join("→"));
    probs.push(...checks(d, "总览").map(x => "总览 " + x));
    for (const t of tabsOf(d).filter(t => t !== "总览")) {
      d.querySelector(`.tab[aria-label="${t}"]`).click();
      await settle();
      probs.push(...checks(d, t).map(x => t + " " + x));
      // 标签栏放不下时右上角的按钮不能被挤出面板（四个都连、Mac 的字体宽）
      const pr = d.querySelector(".panel")?.getBoundingClientRect(), ar = d.querySelector(".p-head .p-actions")?.getBoundingClientRect();
      if (pr && ar && ar.right > pr.right + 0.5) probs.push(t + " 右上角按钮出了面板");
    }
    // 只连一个、不指定打开哪页（第二次启动起就是这样）：面板要落在它的页上，不能停在没连的 Codex 页
    if (on.length === 1) {
      await load(IDS.map(id => (on.includes(id) ? REP[id] : `${KEY[id]}=missing`)).join("&"));
      const sel = D().querySelector(".tab[aria-selected=true]")?.getAttribute("aria-label");
      if (sel !== NAME[on[0]]) probs.push("不带 tab 时打开的是 " + sel);
    }
    out.push(`[${on.join("+") || "都没连"}] ${probs.length ? "⚠ " + probs.join("; ") : "✓"}`);
  }

  // ③ 每个平台的每种状态
  const STATES = {
    codex: ["normal", "plus", "pro20x", "free", "enterprise", "low", "critical", "out", "full", "soon", "reset", "stale", "zero", "scan", "start", "huge", "missing"],
    claude: ["normal", "pro", "max5x", "ultra", "session", "expired", "login", "error", "full", "out", "soon", "huge", "scan", "backfill", "noauth", "missing"],
    agy: ["normal", "free", "ultra", "off", "cached", "unsupported", "error", "scan", "noauth", "missing"],
    ds: ["normal", "usd", "low", "empty", "nokey", "keyonly", "scan", "noauth", "missing"],
    grok: ["normal", "partial", "unknown", "scan", "noauth", "missing"],
    workbuddy: ["normal", "partial", "scan", "noauth", "missing"],
    zcode: ["normal", "local", "stale", "plan", "partial", "scan", "noauth", "missing"],
    minimax: ["normal", "local", "stale", "plan", "partial", "scan", "noauth", "missing"],
  };
  for (const p of IDS) {
    for (const s of STATES[p]) {
      await load(`${KEY[p]}=${s}&tab=${p}&cap=${p}`);
      const d = D();
      const probs = checks(d, p);
      if (p === "agy" && s === "cached") {
        const text = page(d)?.innerText ?? "";
        if (!["69%", "88%", "未同步"].every(v => text.includes(v))) probs.push("上次额度或未同步标记缺失");
        if (!d.querySelector(".capsule")?.innerText.includes("未同步")) probs.push("胶囊未标记历史读数");
      }
      const cap = capText(d);
      const hero = (page(d)?.querySelector(".big, .empty-state, .soon")?.innerText || "").replace(/\s+/g, " ").slice(0, 40);
      d.querySelector('.tab[aria-label="总览"]')?.click();
      await settle();
      const card = cards(d).find(c => c.startsWith(NAME[p])) ?? "（不显示）";
      out.push(`${p}=${s} | 胶囊 ${cap} | 页 ${hero} | 总览卡 ${card}${probs.length ? " ⚠ " + probs.join("; ") : ""}`);
    }
  }
  if (!foreground()) out.push("曾在后台，需在可见窗口核对实际速度");
  console.log(out.join("\n"));
  return out.join("\n");
})();
