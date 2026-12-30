// 前端和 Rust 后台之间的桥。不在 Tauri 里（直接用浏览器打开）时自动换成示例数据，
// 这样界面可以脱离后台单独预览（沿用上游 codex-cockpit 的做法）。
import { demoParams } from "./params";
import { DEFAULT_SOURCE, EMPTY_SNAPSHOTS, sourceId } from "./platforms";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { type Appearance, applyAppearance, getAppearance } from "./theme";
import type { Consent, Desktop, PlatformId, PlatformSnapshot, Setup, Snapshots, SourceId, TasksData, UiState } from "../types";
import { isMac } from "./wheel";
import { demoDataParams, mockSetup, mockSnapshots, mockTasks } from "./mock";

export const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

// 原生 QA 使用独立标识和调试构建。用量、权限和联网操作均走示例，窗口相关命令照常走 Tauri。
const liveData = () => isTauri() && !demoParams().has("sample");
export const showMenuOption = () => isMac() || (!isTauri() && demoParams().has("mac"));

/** 各平台快照（后台每个平台一个低优先级线程，扫完一轮推一次 snapshot 事件） */
export async function getSnapshots(): Promise<Snapshots> {
  if (!liveData()) {
    // 开发核对：?snap=/local/xxx.json 加载后台导出的真实快照（只在 vite 开发服务器里有效，打包后不带）
    const snap = demoParams().get("snap");
    if (import.meta.env.DEV && snap?.startsWith("/local/")) {
      const list = (await fetch(snap).then(r => r.json())) as PlatformSnapshot[];
      const out = { ...EMPTY_SNAPSHOTS };
      for (const s of list) out[s.platform] = s;
      return out;
    }
    // boot=1：后台一直没回应（刚启动、首次连上之前）
    if (demoParams().has("boot")) return new Promise<Snapshots>(() => {});
    return mockSnapshots(demoDataParams());
  }
  const list = await invoke<PlatformSnapshot[]>("get_snapshots");
  const out = { ...EMPTY_SNAPSHOTS };
  for (const s of list) out[s.platform] = s;
  return out;
}

export async function onSnapshot(cb: (id: SourceId, s: PlatformSnapshot) => void): Promise<() => void> {
  if (!liveData()) return () => {};
  return listen<PlatformSnapshot>("snapshot", e => cb(e.payload.platform, e.payload));
}

/** 任务页：各平台按任务（会话）× 模型的累计。打开任务页时取一次，之后跟着快照更新再取 */
export async function getTasks(): Promise<TasksData> {
  if (!liveData()) {
    const q = demoParams().get("tasks");
    return q === "empty" ? { tasks: [], since: {} } : mockTasks(Date.now(), demoDataParams());
  }
  return invoke<TasksData>("get_tasks");
}

export async function refresh(id: PlatformId): Promise<void> {
  if (!liveData()) return;
  await invoke("refresh", { platform: id === "overview" ? null : id });
}

/** DeepSeek API key：存进系统凭据管理器，前端拿不回明文；失败时抛出不含 key 的错误说明 */
export const saveDeepseekKey = (key: string) => (liveData() ? invoke<void>("save_deepseek_key", { key }) : Promise.resolve());
export const clearDeepseekKey = () => (liveData() ? invoke<void>("clear_deepseek_key") : Promise.resolve());

/** 胶囊显示哪个平台：跟随面板最后看的平台页（总览不改变）。两个窗口同源，用 localStorage + storage 事件同步。 */
const CAP_KEY = "uc.capsulePlatform";
export function getCapsulePlatform(): SourceId {
  try {
    const v = localStorage.getItem(CAP_KEY);
    return sourceId(v) ?? DEFAULT_SOURCE;
  } catch {
    return DEFAULT_SOURCE;
  }
}
export function setCapsulePlatform(id: SourceId) {
  try { localStorage.setItem(CAP_KEY, id); } catch { /* 隐私模式等：只在本窗口生效 */ }
}
export function onCapsulePlatform(cb: (id: SourceId) => void): () => void {
  const f = (e: StorageEvent) => { if (e.key === CAP_KEY) cb(getCapsulePlatform()); };
  window.addEventListener("storage", f);
  return () => window.removeEventListener("storage", f);
}

const demoUiListeners = new Set<(s: UiState) => void>();
let demoHidden: SourceId[] = [];
export const DEFAULT_DESKTOP: Desktop = { capsuleVisible: true, panelPinned: false, idleMinutes: 1, menuPercent: true };
let demoDesktop = { ...DEFAULT_DESKTOP };
export async function setDesktop<K extends keyof Desktop>(key: K, value: Desktop[K]) {
  const change = { [key]: value };
  if (isTauri()) return invoke<void>("set_desktop", { change });
  demoDesktop = { ...demoDesktop, ...change };
  const ui = await getUiState();
  for (const listener of demoUiListeners) listener(ui);
}

export const closeIdlePanel = (generation: number, revision: number) => invoke<void>("close_idle_panel", { generation, revision });
export function onPanelHover(cb: (over: boolean) => void) {
  if (!isTauri() || !isMac()) return Promise.resolve(() => {});
  return listen<boolean>("panel-hover", e => cb(e.payload));
}
export function menuSelection(platform: PlatformId, alternate: boolean, sample: number | null, alternateSample: number | null = null) {
  if (isTauri() && isMac()) void invoke("set_menu_selection", { platform, alternate, sample, alternateSample });
}

export async function getUiState(): Promise<UiState> {
  if (!isTauri()) return { hiddenPlatforms: demoHidden, desktop: demoDesktop, panelGeneration: 0, idleRevision: 0, material: "browser", pinned: true, folded: false, panelVisible: true, panelAbove: false, claudeRenew: false, consented: !demoParams().has("welcome") };
  return invoke<UiState>("get_ui_state");
}

/** 面板窗口：后台要展开（带"在胶囊上方"和胶囊中心在面板里的横向位置）或收起时通知前端播动画；收起后窗口由后台延迟隐藏 */
export async function onPanelAnim(cb: (open: boolean, above: boolean | null, anchor: number | null) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const a = await listen<{ above: boolean; anchor: number }>("panel-open", e => cb(true, e.payload.above, e.payload.anchor));
  const b = await listen("panel-close", () => cb(false, null, null));
  return () => { a(); b(); };
}

export async function onUiState(cb: (s: UiState) => void): Promise<() => void> {
  if (!isTauri()) {
    demoUiListeners.add(cb);
    return () => { demoUiListeners.delete(cb); };
  }
  return listen<UiState>("ui-state", e => cb(e.payload));
}

export async function setPlatformVisible(platform: SourceId, visible: boolean): Promise<void> {
  if (isTauri()) return invoke("set_platform_visible", { platform, visible });
  demoHidden = demoHidden.filter(id => id !== platform);
  if (!visible) demoHidden.push(platform);
  const state = await getUiState();
  for (const listener of demoUiListeners) listener(state);
}

export const checkNewPlatforms = () => liveData() ? invoke<void>("check_new_platforms") : Promise.resolve();

/** 胶囊悬停（Mac）：后台按光标位置推"鼠标在不在胶囊上"。WebKit 在 App 不在前台时收不到鼠标离开，靠这个纠正 */
export async function onCapsuleHover(cb: (inside: boolean) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<boolean>("capsule-hover", e => cb(e.payload));
}

export const togglePanel = () => (isTauri() ? invoke<boolean>("toggle_panel") : Promise.resolve(true));
export const hidePanel = (escape = false) => (isTauri() ? invoke("hide_panel", { escape }) : Promise.resolve());
export const setFolded = (folded: boolean) => (isTauri() ? invoke("set_folded", { folded }) : Promise.resolve());
/** 胶囊 ↔ 圆点时圆点贴右边（true）还是左边。浏览器预览：side=r 模拟贴在屏幕右边 */
export const capsuleFoldSide = (folded: boolean) =>
  isTauri() ? invoke<boolean>("capsule_fold_side", { folded }) : Promise.resolve(demoParams().get("side") === "r");
export const setPinned = (pinned: boolean) => (isTauri() ? invoke("set_pinned", { pinned }) : Promise.resolve());
/** 设置里改外观：先在本窗口换上（不等后台），再存进 settings.json、通知另一个窗口；存不进去就换回原来的 */
export const setAppearance = (a: Appearance) => {
  const before = getAppearance();
  applyAppearance(a);
  return isTauri() ? invoke("set_appearance", { value: a }).then(() => undefined, () => applyAppearance(before)) : Promise.resolve();
};
export const setClaudeRenew = (on: boolean) => (liveData() ? invoke("set_claude_renew", { on }) : Promise.resolve(demoSet(s => ({ ...s, claudeRenew: on }))));

/** 按住胶囊拖动：交给系统的窗口拖动（Windows 上会一直跟手直到松开） */
export const startWindowDrag = () => (isTauri() ? getCurrentWindow().startDragging() : Promise.resolve());

/** 面板"仿 Mica"背景：壁纸模糊图（data URL）和它相对面板窗口的位置、大小（CSS 像素）。只在 Windows 正式窗口里有 */
export interface Backdrop { url: string; x: number; y: number; w: number; h: number }
export async function getBackdrop(): Promise<Backdrop | null> {
  if (!isTauri()) return null;
  return invoke<Backdrop | null>("get_backdrop");
}
export async function onBackdrop(cb: (b: Backdrop) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<Backdrop>("backdrop", e => cb(e.payload));
}

// ------------------------------------------------------------------ 欢迎页、授权、开机启动、Claude 连接、更新

/** 浏览器预览：欢迎页和设置页用示例数据，操作只改页面里的状态 */
let demoSetup: Setup | null = null;
const demoListeners = new Set<(s: Setup) => void>();
const demoSet = (f: (s: Setup) => Setup) => {
  demoSetup = f(demoSetup ?? mockSetup());
  for (const l of demoListeners) l(demoSetup);
};

export async function getSetup(): Promise<Setup> {
  if (!liveData()) return (demoSetup ??= mockSetup());
  return invoke<Setup>("get_setup");
}

export async function onSetup(cb: (s: Setup) => void): Promise<() => void> {
  if (!liveData()) {
    demoListeners.add(cb);
    return () => demoListeners.delete(cb);
  }
  return listen<Setup>("setup", e => cb(e.payload));
}

/** 存下授权（欢迎页"开始使用"、设置里改某一项）；autostart 给了就顺便设开机启动 */
export async function saveConsent(consent: Consent, autostart?: boolean, reviewed: SourceId[] = [], change?: keyof Consent): Promise<void> {
  if (!liveData()) return demoSet(s => ({
    ...s, consent: change && s.consent ? { ...s.consent, [change]: consent[change],
      ...(change === "dsBalance" && !consent.dsBalance ? { dsHarnessKey: false } : {}),
    } : consent,
    pendingPlatforms: s.pendingPlatforms.filter(id => !reviewed.includes(id)), autostart: autostart ?? s.autostart,
  }));
  await invoke("save_consent", { consent, autostart: autostart ?? null, reviewed, change: change ?? null });
}

export async function setAutostart(on: boolean): Promise<void> {
  if (!liveData()) return demoSet(s => ({ ...s, autostart: on }));
  await invoke("set_autostart", { on });
}

/** 一键连接 Claude：后台运行 claude auth login，用户在浏览器里点同意 */
export async function claudeConnect(): Promise<void> {
  if (!liveData()) {
    demoSet(s => ({ ...s, connect: "waiting" }));
    window.setTimeout(() => demoSet(s => (s.connect === "waiting" ? { ...s, connect: "done", tools: { ...s.tools, claudeLogin: true } } : s)), 2500);
    return;
  }
  await invoke("claude_connect");
}
export const claudeConnectCancel = () => (liveData() ? invoke<void>("claude_connect_cancel") : Promise.resolve(demoSet(s => ({ ...s, connect: "idle" }))));
export const claudeReopenBrowser = () => (liveData() ? invoke<boolean>("claude_reopen_browser") : Promise.resolve(true));

/** 设置页的"检查"：现在查一次有没有新版本；结果从 setup.update 里来 */
export async function checkUpdate(): Promise<void> {
  if (!liveData()) {
    demoSet(s => ({ ...s, update: { state: "checking", version: null } }));
    window.setTimeout(() => demoSet(s => (s.update.state === "checking" ? { ...s, update: { state: "latest", version: null } } : s)), 900);
    window.setTimeout(() => demoSet(s => (s.update.state === "latest" ? { ...s, update: { state: "idle", version: null } } : s)), 6900);
    return;
  }
  await invoke("check_update_now");
}
export const installUpdate = () => (liveData() ? invoke<void>("install_update") : Promise.resolve(demoSet(s => ({ ...s, update: { ...s.update, state: "downloading" } }))));
