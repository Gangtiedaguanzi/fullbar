// 全组合自动检查：在 preview/m5-states.html 打开后，把整个文件粘进浏览器控制台运行（或用 Claude 的 javascript 工具执行）。
// 跑两组：① 四个平台连 / 没连的 16 种组合（标签栏、总览卡、胶囊平台、滚轮、每页溢出）；② 每个平台的每种状态（胶囊、平台页、总览卡三处的说法）。
// 结果打印成文字，⚠ 后面是发现的问题。全部示例数据，不读任何真实文件。约 3 分钟。
(async () => {
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const D = () => document.getElementById("app").contentDocument;
  const load = async q => { window.loadQ(q); await sleep(1300); };
  const page = d => [...d.querySelectorAll(".page:not(.leave)")].pop();
  const NAME = { codex: "Codex", claude: "Claude Code", agy: "Antigravity", ds: "DeepSeek" };
  const KEY = { codex: "state", claude: "claude", agy: "agy", ds: "ds" };
  const IDS = ["codex", "claude", "agy", "ds"];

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
  const cards = d => [...(page(d)?.querySelectorAll(".pc") ?? [])].map(p => p.innerText.replace(/\s+/g, " "));
  const wheel = async d => {
    const c = d.querySelector(".capsule");
    const seen = [c.dataset.platform];
    for (let k = 0; k < 4; k++) { c.dispatchEvent(new d.defaultView.WheelEvent("wheel", { deltaY: 120, bubbles: true })); await sleep(350); seen.push(c.dataset.platform); }
    return seen;
  };
  const capText = d => {
    const c = d.querySelector(".capsule");
    const last = sel => [...c.querySelectorAll(sel)].pop()?.innerText.trim();
    return `${c.dataset.platform}/${c.dataset.level} ${last(".cap-pct > *") ?? ""} · ${last(".cap-sub > *") ?? ""}`;
  };
  const out = [];

  // ① 16 种连接组合
  const REP = { codex: "state=plus", claude: "claude=normal", agy: "agy=normal", ds: "ds=normal" };
  for (let m = 0; m < 16; m++) {
    const on = IDS.filter((_, i) => m & (1 << i));
    await load(IDS.map(id => (on.includes(id) ? REP[id] : `${KEY[id]}=missing`)).join("&") + "&tab=overview" + (on.length ? "" : "&tasks=empty"));
    const d = D();
    const exp = on.length ? on : IDS;
    const probs = [];
    const tabs = tabsOf(d).filter(t => t !== "总览" && t !== "任务");
    if (tabs.join() !== exp.map(i => NAME[i]).join()) probs.push("标签不符:" + tabs.join());
    // 只连一个：不显示总览、直接进平台页；都没连：总览是一张引导，不是卡片
    if (on.length === 1 && tabsOf(d).includes("总览")) probs.push("只连一个还显示总览");
    if (on.length === 0 && !page(d)?.innerText.includes("还没找到")) probs.push("都没连时没有引导");
    if (on.length > 1 && cards(d).length !== exp.length) probs.push("总览卡数 " + cards(d).length);
    if (!exp.includes(d.querySelector(".capsule").dataset.platform)) probs.push("胶囊停在没连的平台");
    const w = await wheel(d);
    if (w.some(p => !exp.includes(p))) probs.push("滚轮到了没连的平台:" + w.join("→"));
    if (exp.length > 1 && new Set(w).size < exp.length) probs.push("滚轮没走遍:" + w.join("→"));
    probs.push(...checks(d, "总览").map(x => "总览 " + x));
    for (const t of tabsOf(d).filter(t => t !== "总览")) {
      d.querySelector(`.tab[aria-label="${t}"]`).click();
      await sleep(380);
      probs.push(...checks(d, t).map(x => t + " " + x));
      // 标签栏放不下时右上角的按钮不能被挤出面板（四个都连、Mac 的字体宽）
      const pr = d.querySelector(".panel")?.getBoundingClientRect(), ar = d.querySelector(".p-head .p-actions")?.getBoundingClientRect();
      if (pr && ar && ar.right > pr.right + 0.5) probs.push(t + " 右上角按钮出了面板");
    }
    // 只连一个、不指定打开哪页（第二次启动起就是这样）：面板要落在它的页上，不能停在没连的 Codex 页
    if (on.length === 1) {
      await load(IDS.map(id => (on.includes(id) ? REP[id] : `${KEY[id]}=missing`)).join("&"));
      await sleep(400);
      const sel = D().querySelector(".tab[aria-selected=true]")?.getAttribute("aria-label");
      if (sel !== NAME[on[0]]) probs.push("不带 tab 时打开的是 " + sel);
    }
    out.push(`[${on.join("+") || "都没连"}] ${probs.length ? "⚠ " + probs.join("; ") : "✓"}`);
  }

  // ② 每个平台的每种状态
  const STATES = {
    codex: ["normal", "plus", "pro20x", "free", "enterprise", "low", "critical", "out", "full", "soon", "reset", "stale", "zero", "scan", "start", "huge", "missing"],
    claude: ["normal", "pro", "max5x", "ultra", "session", "expired", "login", "error", "full", "out", "soon", "huge", "scan", "backfill", "noauth", "missing"],
    agy: ["normal", "free", "ultra", "off", "unsupported", "error", "scan", "noauth", "missing"],
    ds: ["normal", "usd", "low", "empty", "nokey", "keyonly", "scan", "noauth", "missing"],
  };
  for (const p of IDS) {
    for (const s of STATES[p]) {
      await load(`${KEY[p]}=${s}&tab=${p}&cap=${p}`);
      const d = D();
      const probs = checks(d, p);
      const cap = capText(d);
      const hero = (page(d)?.querySelector(".big, .empty-state, .soon")?.innerText || "").replace(/\s+/g, " ").slice(0, 40);
      d.querySelector('.tab[aria-label="总览"]')?.click();
      await sleep(380);
      const card = cards(d).find(c => c.startsWith(NAME[p])) ?? "（不显示）";
      out.push(`${p}=${s} | 胶囊 ${cap} | 页 ${hero} | 总览卡 ${card}${probs.length ? " ⚠ " + probs.join("; ") : ""}`);
    }
  }
  console.log(out.join("\n"));
  return out.join("\n");
})();
