// 外观：跟随系统 / 深色 / 浅色。html 上的 data-theme（light | dark）决定用哪套颜色令牌（styles.css）。
// 首帧前（main.tsx 里 render 之前）先按上次存下的外观设好，不闪；后台的设置到了再以后台为准。
// 两个窗口（胶囊、面板）同源，共用 localStorage：一边改了，另一边经 storage 事件、或后台的 ui-state 跟着换。
import { demoParams } from "./params";

export type Appearance = "system" | "dark" | "light";
export type Theme = "dark" | "light";

const KEY = "uc.appearance";
let current: Appearance = "system";
const listeners = new Set<(a: Appearance) => void>();

export const normalizeAppearance = (v: string | null | undefined): Appearance => (v === "dark" || v === "light" ? v : "system");
const media = () => (typeof window !== "undefined" && window.matchMedia ? window.matchMedia("(prefers-color-scheme: light)") : null);
export const resolveTheme = (a: Appearance, systemLight = media()?.matches ?? false): Theme => (a === "system" ? (systemLight ? "light" : "dark") : a);

/** 换 data-theme。不是第一次时先关掉过渡两帧（.theme-swap），颜色一次换完；连着换几次时只由最后一次去掉 */
let swaps = 0;
function paint(theme: Theme) {
  const root = document.documentElement;
  if (root.dataset.theme === theme) return;
  const first = root.dataset.theme == null;
  if (!first) {
    const n = ++swaps;
    root.classList.add("theme-swap");
    requestAnimationFrame(() => requestAnimationFrame(() => { if (n === swaps) root.classList.remove("theme-swap"); }));
  }
  root.dataset.theme = theme;
}

function set(a: Appearance, persist: boolean) {
  current = a;
  if (persist) {
    try { localStorage.setItem(KEY, a); } catch { /* 预览里可能没有 */ }
  }
  paint(resolveTheme(a));
  for (const l of listeners) l(a);
}

/** 用某个外观（设置页、后台的 ui-state） */
export function applyAppearance(a: Appearance) {
  if (a === current && document.documentElement.dataset.theme) return;
  set(a, true);
}

export const getAppearance = () => current;
export function onAppearance(cb: (a: Appearance) => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** 启动时调一次（render 之前）。浏览器预览可用 ?theme=light|dark|system 指定 */
export function bootTheme() {
  let stored: string | null = null;
  try { stored = localStorage.getItem(KEY); } catch { /* 没有存储 */ }
  const q = demoParams().get("theme");
  set(normalizeAppearance(q ?? stored), q == null);
  // 跟随系统时，系统换深浅色立即跟着换
  media()?.addEventListener?.("change", () => { if (current === "system") paint(resolveTheme("system")); });
  window.addEventListener("storage", e => { if (e.key === KEY) set(normalizeAppearance(e.newValue), false); });
}
