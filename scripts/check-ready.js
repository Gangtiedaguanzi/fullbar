// 由 build-states.mjs 内联。两套检查必须在同一份、可绘制的示例文档里执行。
window.fullBarChecks = (() => {
  const frame = document.getElementById("app");
  const doc = () => frame.contentDocument;
  let scene, background = false;
  const status = () => {
    if (document.visibilityState !== "visible" || !document.hasFocus()) background = true;
    return document.visibilityState + (document.hasFocus() ? " 前台" : " 未聚焦");
  };
  const timed = async (stage, work) => {
    let timer;
    const timeout = new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(
        `检查超时 · ${stage} · ${status()} · ${scene} · ${doc()?.readyState} · 页面 ${doc()?.querySelectorAll(".p-body > .page").length} · 动画 ${doc()?.getAnimations().length}`
      )), 8000);
    });
    try {
      status();
      return await Promise.race([work(), timeout]);
    } finally { clearTimeout(timer); }
  };
  // 先让点击产生的微任务入队，随后让 iframe 中的 React 提交和被动 effect 执行。
  const task = async () => {
    await Promise.resolve();
    await new Promise(resolve => {
      const c = new (doc().defaultView.MessageChannel)();
      c.port1.onmessage = () => { c.port1.close(); c.port2.close(); resolve(); };
      c.port2.postMessage(0);
    });
  };
  const paint = () => new Promise(resolve => doc().defaultView.requestAnimationFrame(() => resolve()));
  const commit = stage => timed(stage, task);
  // 被下一次切换取消的动画已无效。不能对它重新 play，否则会复活旧页。
  const settle = (fast = false, sampled = []) => timed("动画收尾", async () => {
    await task();
    const pending = [...new Set([...sampled, ...doc().getAnimations()])].filter(a => a.playState !== "idle" &&
      a.playState !== "finished" && Number.isFinite(a.effect?.getComputedTiming().endTime));
    await Promise.all(pending.map(async a => {
      if (fast) a.finish();
      try { await a.finished; } catch (e) { if (e.name !== "AbortError") throw e; }
    }));
    await task();
    await paint();
    await paint();
    await task();
  });
  // WKWebView 的外层 didFinish 可能早于初始 srcdoc。不要在空白文档上覆盖首个场景。
  const ready = (old, q) => timed(q ? "载入示例" : "初始内页", async () => {
    const start = performance.now();
    while (performance.now() - start < 8000) {
      const d = doc();
      const query = d?.defaultView?.__UC_Q;
      if (d && d !== old && d.readyState === "complete" && query && (!q || query.startsWith(q + "&"))
          && d.querySelector(".panel .p-body > .page:not(.leave) > *")) {
        await d.fonts.ready;
        return;
      }
      await new Promise(r => requestAnimationFrame(r));
    }
    throw Error(`内页未就绪 · ${status()} · ${scene}`);
  });
  const load = async q => {
    if (!scene) await ready();
    scene = q;
    const old = doc();
    window.loadQ(q);
    await ready(old, q);
    await settle();
  };
  return { load, commit, settle, foreground: () => !background };
})();
