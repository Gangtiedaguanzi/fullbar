import { demoParams } from "./lib/params";
import { Component, type CSSProperties, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { Capsule } from "./components/Capsule";
import { Panel, type TabId, type Views } from "./components/Panel";
import { Tooltip } from "./components/Tooltip";
import { Welcome } from "./components/Setup";
import { isTauri } from "./lib/bridge";
import { applyAppearance, normalizeAppearance } from "./lib/theme";
import { connectedSources, overviewView, platformView, SOURCES } from "./lib/view";
import { type PanelPhase, useCapsulePlatform, useNow, usePanelPhase, useSetup, useSnapshots, useUiState } from "./lib/hooks";
import type { Material, PlatformId, SourceId } from "./types";

/** 后台存的外观（ui-state 里）到了就按它换主题 */
function useAppearance(a: string | undefined) {
  useEffect(() => { if (a) applyAppearance(normalizeAppearance(a)); }, [a]);
}

function useBodyClass(view: string, material: Material | undefined, still = false) {
  useEffect(() => {
    document.body.className = `view-${view} material-${material ?? "none"}${still ? " still" : ""}`;
  }, [view, material, still]);
}

function useViews() {
  const snaps = useSnapshots();
  const now = useNow();
  const views = useMemo(() => {
    const out = {} as Views;
    for (const id of SOURCES) out[id] = snaps?.[id] ? platformView(snaps[id]!, now) : null;
    return out;
  }, [snaps, now]);
  const overview = useMemo(() => (snaps ? overviewView(snaps, now) : null), [snaps, now]);
  return { snaps, views, overview };
}

/** 胶囊显示的平台：存下来的那个没连（没装、没授权）时，换成第一个已连接的；滚轮只在已连接的平台之间切 */
function shownPlatform(views: Views, p: SourceId) {
  const list = connectedSources(views);
  return [list.includes(p) ? p : list[0], list] as const;
}

function CapsuleWindow() {
  const { views } = useViews();
  const [ui] = useUiState();
  const [stored, setPlatform] = useCapsulePlatform();
  const [platform, sources] = shownPlatform(views, stored);
  useBodyClass("capsule", ui?.material);
  useAppearance(ui?.appearance);
  return <Capsule view={views[platform]} platform={platform} sources={sources} pinned={ui?.pinned ?? true} folded={ui?.folded ?? false} active={ui?.panelVisible ?? false} onPlatform={setPlatform} />;
}

function PanelWindow() {
  const { snaps, views, overview } = useViews();
  const [ui] = useUiState();
  const [phase, above, anchor] = usePanelPhase();
  const [stored, setPlatform] = useCapsulePlatform();
  const [platform] = shownPlatform(views, stored);
  const setup = useSetup();
  useBodyClass("panel", ui?.material);
  useAppearance(ui?.appearance);
  // 首次启动（还没点过"开始使用"）：面板整块显示欢迎页
  const welcome = setup && !setup.consent ? <Welcome setup={setup} /> : undefined;
  return (
    <div className="panel-shell" data-phase={phase} data-above={above ? "1" : undefined} style={anchor != null ? ({ "--anchor": `${anchor}px` } as CSSProperties) : undefined}>
      <Panel key={welcome ? "welcome" : "main"} views={views} overview={overview} snaps={snaps} pinned={ui?.pinned ?? true} initialTab={platform} onPlatform={setPlatform} welcome={welcome} />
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
  const { snaps, views, overview } = useViews();
  const [phase, mounted, openPanel, closePanel] = useDemoPanel(true);
  const isOpen = phase === "open";
  const [folded, setFolded] = useState(q.get("folded") === "1");
  const [pinned, setPinned] = useState(true);
  const tab = (["overview", "tasks", "codex", "claude", "agy", "ds", "settings"] as const).find(t => t === q.get("tab")) as TabId | undefined;
  const setup = useSetup();
  const welcome = setup && !setup.consent ? <Welcome setup={setup} /> : undefined;
  const [stored, setPlatform] = useCapsulePlatform();
  const [platform, sources] = shownPlatform(views, stored);
  const [initialTab] = useState<TabId>(() => tab ?? platform);
  // cap=codex|claude|agy|ds：胶囊先显示哪个平台（不给时跟着 tab）
  useEffect(() => {
    const cap = (["codex", "claude", "agy", "ds"] as const).find(x => x === q.get("cap"));
    if (cap) setPlatform(cap);
    else if (tab && tab !== "overview" && tab !== "tasks" && tab !== "settings") setPlatform(tab);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  // still=1：关掉所有动画（截图用，无头浏览器里弹簧走不完）
  useBodyClass("browser", "browser", q.has("still"));
  return (
    <>
      <div className="desk" aria-hidden="true" />
      <div className="demo-widget">
        <div className="demo-cap"><Capsule view={views[platform]} platform={platform} sources={sources} pinned={pinned} folded={folded} active={isOpen} onPlatform={setPlatform} onToggle={() => (isOpen ? closePanel() : openPanel())} onFold={f => { setFolded(f); if (f) closePanel(); }} onPin={setPinned} /></div>
        {mounted && !folded && (
          <div className={`demo-panel panel-shell${q.get("full") === "1" ? " full" : ""}`} data-phase={phase}>
            <Panel key={welcome ? "welcome" : "main"} views={views} overview={overview} snaps={snaps} pinned={pinned} onClose={closePanel} onPin={setPinned} initialTab={initialTab} onPlatform={setPlatform} welcome={welcome} />
          </div>
        )}
      </div>
      <div className="demo-note">浏览器预览，示例数据。地址栏可加 <code>?claude=expired</code>、<code>agy=off</code>、<code>ds=nokey</code>、<code>state=fiveh</code> 等切换状态</div>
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
