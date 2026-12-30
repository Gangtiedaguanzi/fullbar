import { PlanReadings, usePlanReadings, withPlans } from "./lib/subscriptions";
import { demoParams } from "./lib/params";
import { Component, type CSSProperties, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Capsule } from "./components/Capsule";
import { Panel, TABS, type TabId, type Views } from "./components/Panel";
import { Tooltip } from "./components/Tooltip";
import { Welcome } from "./components/Setup";
import { checkNewPlatforms, isTauri, menuSelection, showMenuOption } from "./lib/bridge";
import { applyAppearance, normalizeAppearance } from "./lib/theme";
import { connectedSources, headline, overviewView, platformView, visibleSnapshots } from "./lib/view";
import { mapSources, sourceId } from "./lib/platforms";
import { type PanelPhase, useCapsulePlatform, useNow, usePanelPhase, useSetup, useSnapshots, useUiState } from "./lib/hooks";
import type { Consent, Material, Setup, SourceId, UiState } from "./types";

/** 后台存的外观（ui-state 里）到了就按它换主题 */
function useAppearance(a: string | undefined) {
  useEffect(() => { if (a) applyAppearance(normalizeAppearance(a)); }, [a]);
}

function useBodyClass(view: string, material: Material | undefined, still = false) {
  useEffect(() => {
    document.body.className = `view-${view} material-${material ?? "none"}${still ? " still" : ""}`;
  }, [view, material, still]);
}

function useViews(ui: UiState | null, consent?: Consent | null) {
  const raw = useSnapshots();
  const hidden = ui?.hiddenPlatforms;
  const plans = usePlanReadings();
  const tick = useNow();
  const snaps = useMemo(() => {
    if (!raw || !hidden) return null;
    const visible = visibleSnapshots(raw, hidden, consent);
    return consent === null || (!plans.zcode && !plans.minimax) ? visible : withPlans(visible, raw, plans, hidden, Date.now());
  }, [raw, hidden, consent, plans, tick]);
  // 快照可能晚于最近一次 30 秒时钟更新，不能把刚收到的读数判为来自未来。
  const now = useMemo(() => Date.now(), [tick, snaps]);
  const views = useMemo(() => mapSources(id => snaps?.[id] ? platformView(snaps[id], now) : null), [snaps, now]);
  const overview = useMemo(() => (snaps ? overviewView(snaps, now) : null), [snaps, now]);
  return { snaps, views, overview, plans };
}

/** 胶囊显示的平台：存下来的那个没连（没装、没授权）时，换成第一个已连接的；滚轮只在已连接的平台之间切 */
function shownPlatform(views: Views, p: SourceId) {
  const list = connectedSources(views);
  const platform = list.includes(p) ? p : list.length ? list[0] : "overview";
  return [platform, list] as const;
}

function CapsuleWindow() {
  const [ui] = useUiState();
  const { views, snaps } = useViews(ui);
  const [stored, setPlatform] = useCapsulePlatform();
  const [platform, sources] = shownPlatform(views, stored);
  useBodyClass("capsule", ui?.material);
  useAppearance(ui?.appearance);
  return <Capsule key={sources.join()} view={platform === "overview" ? null : views[platform]} loading={!snaps} platform={platform} sources={sources} menuOwner={!!ui?.desktop.capsuleVisible && !!snaps} pinned={ui?.pinned ?? true} folded={ui?.folded ?? false} active={ui?.panelVisible ?? false} onPlatform={setPlatform} />;
}

function promptFor(setup: Setup | null) {
  if (!setup) return undefined;
  if (!setup.consent) return <Welcome setup={setup} />;
  if (setup.pendingPlatforms.length && setup.connect !== "waiting" && setup.update.state !== "downloading") {
    return <Welcome key={setup.pendingPlatforms.join()} setup={setup} review />;
  }
}

function PanelWindow() {
  const [ui] = useUiState();
  const setup = useSetup();
  const { snaps, views, overview, plans } = useViews(ui, setup?.consent ?? null);
  const [phase, above, anchor] = usePanelPhase();
  const [stored, setPlatform] = useCapsulePlatform();
  const [platform] = shownPlatform(views, stored);
  useBodyClass("panel", ui?.material);
  useAppearance(ui?.appearance);
  const welcome = promptFor(setup);
  const owner = !!ui && !ui.desktop.capsuleVisible && !!snaps;
  const current = platform === "overview" ? null : views[platform];
  const main = current && (current.quotaState === "ok" || current.quotaState === "loading") ? headline(current) : null;
  const pct = main?.remaining ?? null;
  const otherPct = main && current?.short ? (main === current.short ? current.primary : current.short)?.remaining ?? null : null;
  useEffect(() => {
    if (owner) menuSelection(platform, false, pct, otherPct);
  }, [owner, platform, pct, otherPct]);
  const canCheck = phase === "open" && !!setup?.consent && !setup.pendingPlatforms.length;
  useEffect(() => {
    if (!canCheck) return;
    const check = () => {
      if (!document.activeElement?.matches("input,textarea,[contenteditable=true]")) void checkNewPlatforms();
    };
    check();
    const timer = window.setInterval(check, 60_000);
    return () => window.clearInterval(timer);
  }, [canCheck]);
  return (
    <div className="panel-shell" data-phase={phase} data-above={above ? "1" : undefined} style={anchor != null ? ({ "--anchor": `${anchor}px` } as CSSProperties) : undefined}>
      {setup && ui && <PlanReadings value={plans}>
        <Panel key={welcome ? "welcome" : "main"} setup={setup} hidden={ui.hiddenPlatforms} saveFailed={ui.saveFailed} views={views} overview={overview} snaps={snaps} desktop={ui.desktop} open={phase === "open" && ui.panelVisible} generation={ui.panelGeneration} idleRevision={ui.idleRevision} initialTab={snaps ? platform : stored} onPlatform={setPlatform} welcome={welcome} />
      </PlanReadings>}
      <Tooltip />
    </div>
  );
}

/** 浏览器预览：没有窗口，面板的开合在页面里模拟（收起动画播完再卸载） */
function useDemoPanel(initialOpen: boolean): [PanelPhase, boolean, () => void, () => void] {
  const [phase, setPhase] = useState<PanelPhase>(initialOpen ? "open" : "closed");
  const [mounted, setMounted] = useState(initialOpen);
  const timer = useRef(0);
  const open = () => {
    window.clearTimeout(timer.current);
    setMounted(true);
    requestAnimationFrame(() => requestAnimationFrame(() => setPhase("open")));
  };
  const close = () => {
    setPhase("closing");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => { setMounted(false); setPhase("closed"); }, 240);
  };
  return [phase, mounted, open, close];
}

/** 直接用浏览器打开（不在 Tauri 里）：示例数据 + 模拟桌面背景，方便单独看界面。 */
// 地址栏参数（只在浏览器预览里有效）：state=normal|low|critical|fiveh|reset|zero|missing（Codex），
// claude=normal|expired|login|missing，agy=normal|off|missing，ds=normal|nokey|missing，
// tab=overview|tasks|codex|claude|agy|ds|settings（tasks=empty 看没有任务时），welcome=1 首次启动欢迎页（tools=all|some|mac|loggedin），，folded=1 折叠胶囊，full=1 面板展开全部内容（截长图用），still=1 关动画。
function BrowserDemo() {
  const q = demoParams();
  const [ui] = useUiState();
  const setup = useSetup();
  const { snaps, views, overview, plans } = useViews(ui, setup?.consent ?? null);
  const [phase, mounted, openPanel, closePanel] = useDemoPanel(true);
  const isOpen = phase === "open";
  const [folded, setFolded] = useState(q.get("folded") === "1");
  const [pinned, setPinned] = useState(true);
  const tab = q.get("tab") === "settings" ? "settings" : TABS.find(t => t === q.get("tab"));
  const welcome = promptFor(setup);
  const [stored, setPlatform] = useCapsulePlatform();
  const [platform, sources] = shownPlatform(views, stored);
  const [initialTab] = useState<TabId>(() => tab ?? stored);
  // cap=codex|claude|agy|ds：胶囊先显示哪个平台（不给时跟着 tab）
  useEffect(() => {
    const cap = sourceId(q.get("cap"));
    if (cap) setPlatform(cap);
    else if (tab && tab !== "overview" && tab !== "tasks" && tab !== "settings") setPlatform(tab);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  const shown = ui?.desktop.capsuleVisible ?? true;
  const menu = showMenuOption();
  const [capsulePct, setCapsulePct] = useState<number | null>(null);
  const percent = menu && ui?.desktop.menuPercent ? capsulePct : null;
  // still=1：关掉所有动画（截图用，无头浏览器里弹簧走不完）
  useBodyClass("browser", "browser", q.has("still"));
  return (
    <>
      <div className="desk" aria-hidden="true" />
      <div className="demo-widget">
        {(!shown || menu) && <button className="demo-tray num" aria-label="打开或收起面板" onClick={isOpen ? closePanel : openPanel}>
          <svg viewBox="0 0 22 20" width="20" height="18" fill="currentColor" aria-hidden="true"><rect x="1" y="9" width="5" height="10" rx="2.5"/><rect x="8" y="5" width="5" height="14" rx="2.5"/><rect x="15" y="1" width="5" height="18" rx="2.5"/></svg>
          {menu ? percent != null ? <span>{percent}<small>%</small></span> : null : "系统托盘"}
        </button>}
        <div className={shown ? "demo-cap" : "demo-hidden"} hidden={!shown}><Capsule onPercent={setCapsulePct} key={sources.join()} view={platform === "overview" ? null : views[platform]} loading={!snaps} platform={platform} sources={sources} pinned={pinned} folded={folded} active={isOpen} onPlatform={setPlatform} onToggle={() => (isOpen ? closePanel() : openPanel())} onFold={f => { setFolded(f); if (f) closePanel(); }} onPin={setPinned} /></div>
        {mounted && (!shown || !folded || menu) && setup && ui && (
          <div className={`demo-panel panel-shell${q.get("full") === "1" ? " full" : ""}`} data-phase={phase}>
            <PlanReadings value={plans}>
              <Panel key={welcome ? "welcome" : "main"} setup={setup} hidden={ui.hiddenPlatforms} views={views} overview={overview} snaps={snaps} desktop={ui.desktop} open={isOpen} onClose={closePanel} initialTab={initialTab} onPlatform={setPlatform} welcome={welcome} />
            </PlanReadings>
          </div>
        )}
      </div>
      <Tooltip />
    </>
  );
}

/** 界面出错时的兜底：两个窗口都是透明的，渲染出错会整块消失（胶囊找不回来）。改成一块不透明的"重新加载"（圆点大小也放得下） */
class Crash extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  componentDidCatch(e: unknown) {
    console.error(e);
  }
  render() {
    if (!this.state.failed) return this.props.children;
    return <button className="crash" role="alert" title="界面出错了，点一下重新加载" onClick={() => window.location.reload()}>重新加载</button>;
  }
}

export default function App() {
  const v = demoParams().get("view");
  if (!isTauri()) return <Crash><BrowserDemo /></Crash>;
  return <Crash>{v === "panel" ? <PanelWindow /> : <CapsuleWindow />}</Crash>;
}
