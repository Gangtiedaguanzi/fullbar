import { type CSSProperties, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { flipRow, morph, type MorphOptions } from "../lib/morph";
import { demoParams } from "../lib/params";
import { connectedSources, PLATFORM_NAME, readPct, type PlatformView } from "../lib/view";
import { fProgress, fTime } from "../lib/format";
import { getTasks, hidePanel, refresh, setPinned } from "../lib/bridge";
import { reducedMotion, useBackdrop } from "../lib/hooks";
import type { PlatformId, Snapshots, SourceId, TasksData } from "../types";
import { OverviewPage } from "./OverviewPage";
import { PlatformPage } from "./PlatformPage";
import { TasksPage, type TaskFilter } from "./TasksPage";
import { CloseIcon, GearIcon, PinIcon, RefreshIcon } from "./Icons";
import { OffPage, SettingsPage } from "./Setup";
import { PlatformIcon } from "./PlatformIcon";
import { EmptyIcon } from "./PlatformPage";
import { useIndicator } from "./Motion";
import { panelRect, wallLight } from "../lib/wall";

/** 总览和任务是跨平台的两页（只有图标）；其余是平台页。设置页不在标签栏里，由右上角齿轮打开 */
export type TabId = PlatformId | "tasks" | "settings";
const TABS: (PlatformId | "tasks")[] = ["overview", "tasks", "codex", "claude", "agy", "ds"];
const TAB_NAME = (id: TabId) => (id === "tasks" ? "任务" : id === "settings" ? "设置" : PLATFORM_NAME[id]);
const isCross = (id: TabId): id is "overview" | "tasks" | "settings" => id === "overview" || id === "tasks" || id === "settings";
/** 标签栏放不下时用的短名（全名放悬停提示） */
const TAB_SHORT: Partial<Record<TabId, string>> = { claude: "Claude" };
/** 标签栏收紧的级别：0 全名；1 短名；2 只有当前页显示名字，其余只剩图标 */
type Fit = 0 | 1 | 2;
const tabLabel = (id: TabId, fit: Fit, selected: boolean) =>
  isCross(id) || (fit === 2 && !selected) ? null : fit >= 1 ? TAB_SHORT[id] ?? TAB_NAME(id) : TAB_NAME(id);

export type Views = Record<SourceId, PlatformView | null>;

interface Props {
  views: Views;
  overview: PlatformView | null;
  snaps: Snapshots | null;
  pinned: boolean;
  onClose?: () => void;
  onPin?: (p: boolean) => void;
  initialTab?: TabId;
  /** 切到某个平台页（总览除外）：胶囊跟着显示这个平台 */
  onPlatform?: (id: SourceId) => void;
  /** 首次启动：整块面板显示欢迎页（没有标签栏） */
  welcome?: ReactNode;
}

/** 一页；leaving：已经换走、过渡还没播完的旧页（过渡怎么做见 lib/morph.ts） */
interface PageItem { id: number; tab: TabId; leaving?: boolean }
/** 连点时最多留几张还在过渡的旧页（再早的直接卸掉，那时它们已经几乎看不见） */
const MAX_LEAVING = 2;
/** 过渡参数：系统"减少动态效果"；预览里 slow=5 慢放 */
const morphOptions = (): MorphOptions => ({ reduced: reducedMotion(), slow: Number(demoParams().get("slow")) || 1 });

export function Panel({ views, overview, snaps, pinned, onClose, onPin, initialTab = "codex", onPlatform, welcome }: Props) {
  const [tab, setTab] = useState<TabId>(initialTab);
  // 仿 Mica：壁纸模糊图解码好了再淡入，之前是纯色半透明底
  const bd = useBackdrop();
  const [bdReady, setBdReady] = useState<string | null>(null);
  // 壁纸图解码一次（换了图才重来；图还没解完又换了图，旧的作废）
  const [bdData, setBdData] = useState<{ url: string; data: ImageData } | null>(null);
  useEffect(() => {
    const url = bd?.url;
    if (!url) return;
    let alive = true;
    const img = new Image();
    img.onload = () => {
      if (!alive) return;
      try {
        const c = document.createElement("canvas");
        c.width = img.naturalWidth; c.height = img.naturalHeight;
        const g = c.getContext("2d");
        if (g) { g.drawImage(img, 0, 0); setBdData({ url, data: g.getImageData(0, 0, c.width, c.height) }); }
      } catch { /* 量不出就用默认 .5 */ }
      setBdReady(url);
    };
    img.src = url;
    return () => { alive = false; img.onload = null; };
  }, [bd?.url]);
  // 面板下壁纸的亮度（0–1）：底色调浓度跟着它走（见 lib/wall.ts、styles.css .panel > .bd，变化时 .4 秒过渡）
  const [wg, setWg] = useState<number | null>(null);
  useEffect(() => {
    if (!bd || bdData?.url !== bd.url) return;
    const { data } = bdData;
    const v = wallLight(data.data, data.width, data.height, panelRect(data.width, data.height, bd, window.innerWidth, window.innerHeight));
    if (v != null) setWg(v);
  }, [bdData, bd?.url, bd?.x, bd?.y]); // eslint-disable-line react-hooks/exhaustive-deps
  const [tasks, setTasks] = useState<TasksData | null>(null);
  const [taskFilter, setTaskFilter] = useState<TaskFilter>("all");
  // 任务数据：先取一次，之后跟着快照更新再取（后台每轮扫描后推快照）；不在任务页时最多每 20 秒取一次，
  // 限流期间来的更新留到期满再取（不丢最后一次）；启动时后台还没就绪会取失败，3 秒后重试
  const tasksAt = useRef(0);
  const tasksTimer = useRef<number | undefined>(undefined);
  useEffect(() => {
    const run = () => {
      tasksAt.current = Date.now();
      getTasks().then(setTasks).catch(() => { tasksTimer.current = window.setTimeout(run, 3000); });
    };
    const wait = tab === "tasks" ? 0 : Math.max(0, 20_000 - (Date.now() - tasksAt.current));
    window.clearTimeout(tasksTimer.current);
    tasksTimer.current = window.setTimeout(run, wait);
    return () => window.clearTimeout(tasksTimer.current);
  }, [snaps, tab === "tasks"]); // eslint-disable-line react-hooks/exhaustive-deps
  const [pages, setPages] = useState<PageItem[]>(() => [{ id: 0, tab: initialTab }]);
  const seq = useRef(0);
  const body = useRef<HTMLDivElement>(null);
  const nav = useRef<HTMLElement>(null);
  // 标签栏放不下（四个平台都连上，Mac 的 SF 字体比 Segoe 宽）：逐级收紧名字，右边的按钮永远不被挤出面板。
  // 标签组合变了从全名重新量；量在绘制前做完，看不到中间状态
  const [fit, setFit] = useState<Fit>(0);
  useIndicator(nav, tab, fit);
  const close = onClose ?? (() => void hidePanel());
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") close(); };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });
  // 换页：新页在点击的这一刻就建好（各项直接是新值），旧页留在原地；画出来之前按区块对齐两页，
  // 逐块决定原地换 / 滑过去 / 淡入淡出（lib/morph.ts）。动画播完卸掉旧页；被下一次换页打断时由下一次接着管
  const morphed = useRef(0);
  const morphGen = useRef(0);
  useLayoutEffect(() => {
    const cur = pages[pages.length - 1];
    if (!cur || cur.id === morphed.current || !body.current) return;
    morphed.current = cur.id;
    const el = (id: number) => body.current!.querySelector<HTMLElement>(`:scope > [data-page="${id}"]`);
    const to = el(cur.id);
    const olds = pages.filter(p => p.leaving).map(p => el(p.id)).filter((x): x is HTMLElement => !!x);
    if (!to || !olds.length) return;
    const gen = ++morphGen.current;
    const done = () => { if (gen === morphGen.current) setPages(ps => ps.filter(p => !p.leaving)); };
    morph(to, olds, morphOptions()).then(done, () => { /* 被下一次换页打断 */ });
  }, [pages]);
  /** 换页前标签栏各项的位置（标签栏收紧时换页会让别的标签左右挪，挪的那一下滑过去） */
  const tabsBefore = useRef<Map<string, number> | null>(null);
  /** 打开设置前在看的页（再点齿轮回到这里） */
  const beforeSettings = useRef<TabId>(initialTab);
  const go = (id: TabId) => {
    if (id === tab) return;
    if (id === "settings") beforeSettings.current = tab;
    const btns = Array.from(nav.current?.querySelectorAll<HTMLElement>(":scope > .tab") ?? []);
    tabsBefore.current = new Map(btns.map(b => [b.dataset.tab ?? "", b.getBoundingClientRect().left]));
    setTab(id);
    setPages(ps => [...ps.map(p => (p.leaving ? p : { ...p, leaving: true })).slice(-MAX_LEAVING), { id: ++seq.current, tab: id }]);
    if (!isCross(id)) onPlatform?.(id);
  };
  /** 平台页账户卡里的"任务"：跳到任务页，只看这个平台 */
  const openTasks = (id: SourceId) => { setTaskFilter(id); go("tasks"); };
  const taskCount = (id: SourceId) => (tasks ? tasks.tasks.filter(t => t.platform === id).length : null);
  /** 还在首次补读任务明细的平台（正在读、一个任务都还没有） */
  const reading = (Object.keys(views) as SourceId[]).filter(id => views[id]?.scanning && taskCount(id) === 0);
  const readProgress: Partial<Record<SourceId, number>> = {};
  for (const id of reading) {
    const n = readPct(views[id]!);
    if (n != null) readProgress[id] = n;
  }
  // 没连的平台不进标签栏（正停在那一页时留着，免得标签栏里找不到当前页）
  const sources = connectedSources(views);
  // 只连了一个平台：总览和它的平台页几乎一样，不放总览，直接进平台页
  const single = sources.length === 1;
  const shownTabs = TABS.filter(id => (id === "overview" ? !single || tab === "overview" : isCross(id) || sources.includes(id) || id === tab));
  useEffect(() => {
    if (single && tab === "overview") go(sources[0]);
  }, [single, tab]); // eslint-disable-line react-hooks/exhaustive-deps
  // 停在没连的平台页上：面板在快照到之前就建好了，那时所有平台都算已连接，打开的页取的是上次记下的平台（默认 Codex）。
  // 快照到了发现它没连，就换到胶囊显示的那个平台（第一个已连接的），并记下来
  const srcKey = sources.join();
  useEffect(() => {
    if (snaps && !isCross(tab) && !sources.includes(tab)) go(sources[0]);
  }, [srcKey, tab, !!snaps]); // eslint-disable-line react-hooks/exhaustive-deps
  const tabsKey = shownTabs.join();
  useLayoutEffect(() => setFit(0), [tabsKey]);
  useLayoutEffect(() => {
    const n = nav.current;
    if (n && fit < 2 && n.scrollWidth > n.clientWidth + 1) setFit(f => (f < 2 ? ((f + 1) as Fit) : f));
  });
  // 换页后标签栏里挪了位置的标签滑过去（放在收紧之后：收紧会在同一次绘制前再排一遍，按最后的位置算）
  useLayoutEffect(() => {
    const before = tabsBefore.current;
    if (!before || !nav.current) return;
    flipRow(Array.from(nav.current.querySelectorAll<HTMLElement>(":scope > .tab")), before, b => b.dataset.tab ?? "", morphOptions());
    // 收紧那一轮还会再跑一次，用同一份旧位置；画出来以后就作废
    const raf = requestAnimationFrame(() => { if (tabsBefore.current === before) tabsBefore.current = null; });
    return () => cancelAnimationFrame(raf);
  }, [tab, fit]);
  const cross = isCross(tab);
  const v = cross ? overview : views[tab];
  const snap = cross ? null : snaps?.[tab] ?? null;
  const scanning = cross ? Object.values(views).some(x => x?.scanning) : !!v?.scanning;
  const failed = cross ? Object.values(snaps ?? {}).reduce((a, s) => a + (s?.failedFiles ?? 0), 0) : snap?.failedFiles ?? 0;
  const scannedAtMs = cross ? Math.max(0, ...Object.values(snaps ?? {}).map(s => s?.scannedAtMs ?? 0)) || null : snap?.scannedAtMs ?? null;
  // 读取状态不常驻显示，放在刷新按钮的悬停提示里
  const refreshTip = [
    scanning ? fProgress(v?.progress) : scannedAtMs ? `${fTime(new Date(scannedAtMs))} 读取` : null,
    snap ? (v?.found ? `本机日志（${snap.homeLabel}）` : `没有找到 ${snap.homeLabel}`) : null,
    failed ? `${failed} 个文件读不了` : null,
    "点一下重新读取",
  ].filter(Boolean).join("\n");
  const ready = cross ? !!snaps : !!views[tab];
  // 后台还没回应（刚启动）：过一会儿还没有数据才显示"正在读取"，平时一闪而过的空白不出字
  const booting = <section className="empty-state boot"><EmptyIcon kind="wait" /><h4>正在读取</h4></section>;
  const content = (p: PageItem) => {
    if (p.tab === "overview") return snaps ? <OverviewPage all={overview} views={views} onOpen={go} /> : booting;
    if (p.tab === "tasks") return <TasksPage data={tasks} filter={taskFilter} onFilter={setTaskFilter} reading={reading} progress={readProgress} sources={sources} />;
    if (p.tab === "settings") return <SettingsPage />;
    const pv = views[p.tab];
    if (pv?.off) return <OffPage id={p.tab} />;
    if (pv) return <PlatformPage v={pv} taskCount={taskCount(p.tab)} onTasks={() => openTasks(p.tab as SourceId)} />;
    return snaps ? (
      <section className="soon">
        <PlatformIcon id={p.tab} size={48} />
        <h4>{PLATFORM_NAME[p.tab]}</h4>
        <p className="muted">即将支持</p>
      </section>
    ) : booting;
  };
  const backdrop = bd && (
    <div className={`bd${bdReady === bd.url ? " on" : ""}`} aria-hidden="true"
      style={{ backgroundImage: `url("${bd.url}")`, backgroundPosition: `${bd.x}px ${bd.y}px`, backgroundSize: `${bd.w}px ${bd.h}px`, ...(wg != null ? { "--wg": wg } : {}) } as CSSProperties} />
  );
  if (welcome) {
    return (
      <section className="panel glass" data-platform="overview" aria-label="欢迎">
        {backdrop}
        <div className="p-body"><div className="page">{welcome}</div></div>
      </section>
    );
  }
  const onSettings = tab === "settings";
  return (
    <section className="panel glass" data-platform={onSettings ? "overview" : tab} aria-label="用量面板">
      {backdrop}
      <header className="p-head">
        <nav className={`tabs${onSettings ? " none" : ""}`} role="tablist" aria-label="平台" ref={nav}>
          <span className="ind" aria-hidden="true" />
          {shownTabs.map(id => {
            const label = tabLabel(id, fit, tab === id);
            return (
              <button key={id} data-tab={id} className={`tab${label ? "" : " icon-only"}`} role="tab" aria-selected={tab === id} aria-label={TAB_NAME(id)} data-tip={label === TAB_NAME(id) ? undefined : TAB_NAME(id)} onClick={() => go(id)}>
                <PlatformIcon id={id} size={16} />
                {label && <span className="tab-name">{label}</span>}
              </button>
            );
          })}
        </nav>
        <div className="p-actions">
          {ready && !onSettings && (
            <button className={`icon-btn${scanning ? " spin" : ""}${failed ? " warn" : ""}`} data-tip={refreshTip} aria-label="重新读取" onClick={() => void refresh(cross ? "overview" : tab)}><RefreshIcon /></button>
          )}
          <button className={`icon-btn${onSettings ? " on" : ""}`} aria-pressed={onSettings} aria-label="设置" data-tip={onSettings ? "返回" : "设置"} onClick={() => go(onSettings ? beforeSettings.current : "settings")}><GearIcon /></button>
          <button className={`icon-btn${pinned ? " on" : ""}`} aria-pressed={pinned} aria-label={pinned ? "已置顶" : "未置顶"} data-tip={pinned ? "已置顶 · 点一下取消" : "未置顶 · 点一下置顶"} onClick={() => (onPin ?? setPinned)(!pinned)}><PinIcon on={pinned} /></button>
          <button className="icon-btn" data-tip="收起（Esc）" aria-label="收起" onClick={close}><CloseIcon /></button>
        </div>
      </header>
      <div className="p-body" ref={body}>
        {pages.map(p => (
          <div key={p.id} data-page={p.id} className={`page${p.leaving ? " leave" : ""}`} data-platform={p.tab} aria-hidden={p.leaving || undefined}>
            {content(p)}
          </div>
        ))}
      </div>
    </section>
  );
}
