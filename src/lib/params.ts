// 浏览器预览参数：平常读地址栏；全情景预览页（preview/m5-states.html）把应用放进 iframe 时，
// 先在页面里写 window.__UC_Q = "state=plus&tab=codex"，这里优先用它（srcdoc 里地址栏没有参数）。
declare global {
  interface Window { __UC_Q?: string }
}

export const demoParams = () =>
  new URLSearchParams(typeof window === "undefined" ? "" : window.__UC_Q ?? window.location.search);
