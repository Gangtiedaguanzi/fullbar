// 与 states-check.js 共用全情景检查页。逐个检查只用 1～5 家，以及两款独立订阅与本机记录的搭配。
// 此处检查最终布局和可见性，连续过渡与中断由 switch-check.js 单独覆盖。
(async () => {
  const { load, settle } = window.fullBarChecks;
  const ids = ["codex", "claude", "agy", "ds", "grok", "workbuddy", "zcode", "minimax"];
  const out = window.partialCheckResults = [];
  const bounds = e => e.getBoundingClientRect();
  const label = id => id === "codex" ? "state" : id;
  const agents = ["zcode", "minimax"];
  async function check(theme, states, cap, kind) {
    const on = ids.filter(id => states[id] && states[id] !== "missing" && states[id] !== "noauth");
    const tasks = on.filter(id => states[id] !== "plan");
    const query = ids.map(id => label(id) + "=" + (states[id] || "missing")).join("&") +
      "&tab=overview&cap=" + cap + "&theme=" + theme + "&still=1";
    await load(query);
    const doc = document.getElementById("app").contentDocument;
    const q = s => doc.querySelector(s);
    const all = s => [...doc.querySelectorAll(s)];
    const issues = [];
    const expect = (ok, err) => { if (!ok) issues.push(err); };
    const tabs = all(".tab").map(b => b.dataset.tab);
    const expected = [...(on.length > 1 ? ["overview"] : []), ...(tasks.length ? ["tasks"] : []), ...on];
    expect(tabs.join() === expected.join(), "标签 " + tabs.join());
    expect(doc.documentElement.dataset.theme === theme, "主题错误");
    expect(q(".tab[aria-selected=true]")?.dataset.tab === (on.length === 1 ? on[0] : "overview"), "初始页错误");
    const capsule = q(".capsule");
    const page = () => q(".page:not(.leave)");
    function fits() {
      const panel = bounds(q(".panel"));
      const capRect = bounds(capsule);
      for (const e of all(".tabs .tab,.p-actions,.pc,.spotlight,.stat,.qcol,.acct,.cap-pct,.cap-sub,.cap-logo")) {
        const b = bounds(e), r = capsule.contains(e) ? capRect : panel;
        if (b.width && (b.left < r.left - 1 || b.right > r.right + 1 || b.bottom > r.bottom + 1 ||
          e.scrollWidth > e.clientWidth + 2 && e.clientWidth && e.matches(".pc,.cap-pct,.cap-sub,.tab"))) issues.push("溢出 " + e.className);
      }
      expect(!/undefined|NaN|Infinity|\[object/.test(page().innerText), "异常数字");
      expect(page().scrollHeight <= page().clientHeight + 1, "详情需要滚动");
    }
    const activeCap = id => {
      expect(capsule.dataset.platform === id, "胶囊错位 " + capsule.dataset.platform);
      if (!agents.includes(id)) return;
      const text = capsule.innerText;
      if (states[id] === "local") expect(text.includes("今日用量") && !text.includes("%"), "用量误报额度");
      else if (states[id] === "stale") expect(text.includes("待刷新") && !text.includes("%"), "旧额度仍显示");
      else expect(text.includes(id === "zcode" ? "48%" : "81%"), "两档余量未取较低值");
    };
    activeCap(cap);
    fits();
    if (on.length > 1) {
      const chips = all(".overview-switch .pc");
      expect(chips.map(e => e.dataset.platform).join() === on.join(), "总览平台不匹配");
      for (const b of chips.filter(e => agents.includes(e.dataset.platform))) {
        b.click(); await settle();
        expect(q(".spotlight")?.dataset.focus === b.dataset.platform, "焦点未切换");
        if (states[b.dataset.platform] === "plan") {
          const trend = q(".overview-trend")?.innerText ?? "";
          expect(!trend.includes("用量") && trend.includes(b.dataset.platform === "zcode" ? "63%" : "92%"), "未显示另一档订阅余量");
          if (!tasks.length) expect(page().innerText.includes("暂无本机用量"), "缺少用量状态");
        }
        activeCap(cap);
        fits();
      }
    }
    for (const id of on.filter(x => agents.includes(x))) {
      const button = q('.tab[data-tab="' + id + '"]');
      if (!button) { issues.push("缺少详情 " + id); continue; }
      button.click(); await settle(); activeCap(id); fits();
      const view = page().innerText;
      expect(view.includes("仅显示订阅余量") === (states[id] === "plan"), "记录范围错误");
      if (states[id] === "normal" || states[id] === "plan") {
        expect((id === "zcode" ? ["48%", "63%"] : ["92%", "81%"]).every(v => view.includes(v)), "详情额度错误");
      }
      if (states[id] === "stale") expect(!q(".qcol").innerText.includes("%"), "过期读数");
      if (states[id] === "local") expect(view.includes("近 7 天用量"), "缺少本机用量");
    }
    out.push({ theme, kind, on, states, cap, issues: [...new Set(issues)] });
  }
  for (const theme of ["light", "dark"]) {
    for (let mask = 1; mask < 2 ** ids.length; mask++) {
      const on = ids.filter((_, i) => mask & (1 << i));
      if (on.length > 5) continue;
      await check(theme, Object.fromEntries(on.map(id => [id, "normal"])), on[0], "subset");
    }
    for (const a of ["normal", "plan", "local", "stale", "missing"]) {
      for (const b of ["normal", "plan", "local", "stale", "missing"]) {
        if (a !== "missing" || b !== "missing") await check(theme, { zcode: a, minimax: b }, a === "missing" ? "minimax" : "zcode", "mixed");
      }
    }
  }
  const bad = out.filter(row => row.issues.length);
  console.log(out.length + " 项，" + bad.length + " 项有告警", bad);
  return out;
})();
