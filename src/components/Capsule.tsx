import { useEffect, useRef, useState } from "react";
import { agyLastReading, balanceLevel, headline, quotaLevel, readPct, stateLabel, tokTotal, type PlatformView, type WindowView } from "../lib/view";
import { PLATFORMS, SOURCES } from "../lib/platforms";
import { Slot } from "./Motion";
import type { SourceId } from "../types";
import { PlatformIcon } from "./PlatformIcon";
import { fDur, fTok, moneyParts } from "../lib/format";
import { capsuleFoldSide, menuSelection, onCapsuleHover, setFolded, setPinned, startWindowDrag, togglePanel } from "../lib/bridge";
import { reducedMotion, useSpring } from "../lib/hooks";
import { isMac, newWheelState, wheelStep, wheelTime } from "../lib/wheel";
import { FoldIcon, PinIcon } from "./Icons";

/** 额度圆环：viewBox 与显示尺寸一致（1 单位 = 1px），旋转写在 SVG 内部（不用 CSS transform，
 *  避免被合成成位图后在高分屏上放大发糊），和外层容器严格同心 */
export function Ring({ pct, size = 40, stroke = 4 }: { pct: number | null; size?: number; stroke?: number }) {
  const m = size / 2, r = m - stroke / 2, c = 2 * Math.PI * r, f = Math.max(0, Math.min(100, pct ?? 0)) / 100;
  return (
    <svg viewBox={`0 0 ${size} ${size}`} width={size} height={size} shapeRendering="geometricPrecision" aria-hidden="true">
      <circle className="trk" cx={m} cy={m} r={r} fill="none" strokeWidth={stroke} />
      {pct != null && (
        <circle className="arc" cx={m} cy={m} r={r} fill="none" stroke="var(--level)" strokeWidth={stroke} strokeLinecap="round"
          transform={`rotate(-90 ${m} ${m})`} strokeDasharray={`${(c * f).toFixed(2)} ${c.toFixed(2)}`} />
      )}
    </svg>
  );
}

/** 圆环中心的小标签：周 / 5h（只在能切换时显示） */
const windowTag = (w: WindowView, isShort: boolean) => (isShort ? `${Math.round((w.windowMinutes ?? 300) / 60)}h` : "周");

interface Props {
  view: PlatformView | null;
  platform: SourceId | "overview";
  loading?: boolean;
  pinned: boolean;
  folded: boolean;
  /** 浏览器预览里没有窗口：由外层处理开合 */
  onToggle?: () => void;
  onFold?: (folded: boolean) => void;
  onPin?: (pinned: boolean) => void;
  /** 面板开着：胶囊不变淡 */
  active?: boolean;
  menuOwner?: boolean;
  onPercent?: (value: number | null) => void;
  /** 滚轮切换平台 */
  onPlatform?: (id: SourceId) => void;
  /** 滚轮能切到的平台（只有已连接的）；不给就是全部 */
  sources?: SourceId[];
}

/** 胶囊 ↔ 圆点收拢 / 长开的时长（和 styles.css 里 .capsule.folding / .opening 一致） */
const FOLD_MS = 260;

/** 鼠标离开胶囊多久后变淡 */
const IDLE_MS = 6000;
/** 剩余低于这个百分比时圆环闪一下（每个额度窗口掉到这以下只闪一次，回升后再掉下来才再闪） */
const FLASH_BELOW = 10;

export function Capsule({ view, platform, loading, pinned, folded, onToggle, onFold, onPin, active = false, menuOwner = false, onPercent, onPlatform, sources = SOURCES }: Props) {
  // 有两个额度窗口（本周 + 5 小时）时，点圆环在两者之间切换；只有一个窗口的平台点圆环和点别处一样打开面板
  // 默认显示剩得少的那个（5 小时更紧就先显示 5 小时，和总览卡片同一个，见 view.ts 的 headline）；shortFor：用户在这个平台上点圆环换过一次。换了平台自然回到默认
  const [shortFor, setShortFor] = useState<SourceId | null>(null);
  // 平台的主额度（Codex / Claude 本周，Antigravity 剩余最少的一组）；DeepSeek 没有额度，显示余额
  const weekly = view?.primary ?? null;
  const short = weekly ? view?.short ?? null : null;
  const preferShort = !!short && !!view && headline(view) === short;
  const canSwitch = !!short;
  useEffect(() => { setShortFor(null); }, [platform, canSwitch]);
  const alternate = canSwitch && shortFor === platform;
  const showShort = preferShort !== alternate;
  const money = platform === "ds" && view?.balance ? moneyParts(view.balance.amount, view.balance.currency) : null;
  const w = canSwitch && showShort ? short : weekly;
  const pct = w ? w.remaining : null;
  const menuPct = view?.quotaState === "ok" || view?.quotaState === "loading" ? pct : null;
  useEffect(() => {
    if (menuOwner) menuSelection(platform, alternate, menuPct);
    onPercent?.(menuPct);
  }, [menuOwner, platform, alternate, menuPct, onPercent]);
  // DeepSeek 余额：用完红、偏低黄，够用不标
  const bal = money ? balanceLevel(view!.balance) : null;
  const lastReading = view && agyLastReading(view);
  const level = pct == null ? bal?.level ?? "none" : lastReading ? "none" : quotaLevel(pct);
  // 圆环弧线（和折叠时圆点里的数字）由弹簧驱动，切换时平滑过去；文字用翻牌槽换
  const shown = useSpring(pct ?? 0);
  const state = view && view.quotaState !== "ok" && view.quotaState !== "loading" ? lastReading?.label ?? stateLabel(platform, view.quotaState) : null;
  const stale = !!w && !!state;
  // 首次读取有进度时（Codex 按文件数、Claude 补读按 MB）带上百分比
  const pctRead = view ? readPct(view) : null;
  const usage = view && platform !== "overview" && !PLATFORMS[platform].quota && !view.plan ? fTok(view.d1 && tokTotal(view.d1)) : null;
  const sub = !view
    ? loading ? "读取中…" : "选择平台"
    : usage ? "今日用量"
    : money
      ? bal ? `余额${bal.word}` : "余额"
      : w
        // 额度记录过旧（待刷新）或这次没取到（暂时取不到）：显示状态词、数字变淡，不和新数据长得一样
        ? stale ? state! : w.inferred ? "已重置" : w.leftMs == null ? "重置时间未知" : `${fDur(w.leftMs)}后重置`
        // 没开启 / 没找到优先于额度状态词（没装 Antigravity 时不该显示"未运行"）
        : view.plan && !view.primary && (platform === "zcode" || platform === "minimax") ? (state ?? "不限")
        : view.off ? "未开启" : !view.found ? "未找到数据" : state ?? (pctRead != null ? `读取中 ${pctRead}%` : view.scanning || platform === "ds" ? "读取中…" : "暂无额度");
  // 能切换时标"周 / 5h"；不能切换但主额度不是每周的（例如只有 5 小时额度的免费档）也标出来，免得误以为是每周
  const tag = !w ? null : canSwitch ? windowTag(w, w === short) : (w.windowMinutes ?? 1e9) < 7 * 1440 ? windowTag(w, true) : null;
  const down = useRef<{ x: number; y: number; dragging: boolean; onRing: boolean } | null>(null);
  // 翻牌方向：换平台按标签栏顺序（往右的平台往上翻）；同一平台切到 5 小时往上翻、切回本周往下翻
  const last = useRef({ platform, tag });
  let dir = 1;
  if (last.current.platform !== platform && platform !== "overview" && last.current.platform !== "overview") dir = Math.sign(SOURCES.indexOf(platform) - SOURCES.indexOf(last.current.platform)) || 1;
  else if (last.current.tag !== tag) dir = tag && tag !== "周" ? 1 : -1;
  useEffect(() => { last.current = { platform, tag }; });
  // 内容"身份"变了（平台、额度窗口、有无数据）才翻牌；倒计时每分钟变一次只原地更新，不抢注意力
  const ident = `${platform}|${tag ?? ""}|${money ? "m" : pct == null ? "n" : "p"}`;

  // 空闲变淡：鼠标离开 6 秒后变半透明，移上来恢复；面板开着、圆环在闪时不变淡
  // 悬停：鼠标事件 + 后台按光标位置纠正（Mac 上 App 不在前台时收不到鼠标离开，见 styles.css 的 .capsule.hover）
  const [hover, setHover] = useState(false);
  useEffect(() => {
    let off: (() => void) | undefined, alive = true;
    onCapsuleHover(setHover).then(f => (alive ? (off = f) : f()));
    return () => { alive = false; off?.(); };
  }, []);
  const [idle, setIdle] = useState(false);
  useEffect(() => {
    if (hover || active) { setIdle(false); return; }
    const t = window.setTimeout(() => setIdle(true), IDLE_MS);
    return () => window.clearTimeout(t);
  }, [hover, active]);

  // 额度低于 10%：圆环闪一下（同一平台同一额度窗口只闪一次）
  const flashed = useRef(new Set<string>());
  const [flash, setFlash] = useState(0);
  const lowKey = `${platform}|${tag ?? ""}`;
  const isLow = !lastReading && pct != null && pct < FLASH_BELOW;
  useEffect(() => {
    if (!isLow) { flashed.current.delete(lowKey); return; }
    if (flashed.current.has(lowKey)) return;
    flashed.current.add(lowKey);
    setFlash(n => n + 1);
  }, [isLow, lowKey]);
  const flashing = flash > 0;
  useEffect(() => {
    if (!flash) return;
    const t = window.setTimeout(() => setFlash(0), 1700);
    return () => window.clearTimeout(t);
  }, [flash]);

  // 滚轮切换平台（按标签栏顺序，循环）；Mac 上一次滚动只切一格（见 lib/wheel.ts）
  const wheel = useRef(newWheelState());
  const onWheel = (e: React.WheelEvent) => {
    if (!onPlatform) return;
    const mac = isMac();
    const step = wheelStep(wheel.current, e.deltaX, e.deltaY, wheelTime(e, mac), mac);
    if (!step) return;
    if (sources.length < 2 || platform === "overview") return;
    const i = Math.max(0, sources.indexOf(platform));
    onPlatform(sources[(i + step + sources.length) % sources.length]);
  };

  // 胶囊 ↔ 圆点：圆点就是左端的圆环（贴屏幕右边时圆点留在右边，side = "r"）。
  // 折叠：先问后台圆点留哪边，在原窗口里播完收拢，再让后台把窗口缩成圆点；
  // 展开：先让后台把窗口放大（透明，看不出来），圆点留在原处，等 folded 变 false 再长开。两边按同一条规则算，不会跳。
  const [morph, setMorph] = useState<"folding" | "opening" | null>(null);
  const [side, setSide] = useState<"l" | "r">("l");
  const busy = useRef(false);
  const applyFold = (f: boolean) => Promise.resolve((onFold ?? setFolded)(f));
  const fold = async (f: boolean) => {
    if (busy.current) return;
    busy.current = true;
    try {
      const right = await capsuleFoldSide(f).catch(() => false);
      setSide(right ? "r" : "l");
      setMorph(f ? "folding" : "opening");
      if (f) await new Promise(r => window.setTimeout(r, reducedMotion() ? 0 : FOLD_MS));
      await applyFold(f).catch(() => {});
    } finally {
      busy.current = false;
      // 后台没回来（出错）时别一直卡在中间状态
      window.setTimeout(() => setMorph(m => (m === (f ? "folding" : "opening") ? null : m)), 1500);
    }
  };
  useEffect(() => {
    if (morph === "folding" && folded) setMorph(null);
    if (morph === "opening" && !folded) {
      const t = window.setTimeout(() => setMorph(null), reducedMotion() ? 0 : FOLD_MS + 200);
      return () => window.clearTimeout(t);
    }
  }, [folded, morph]);

  const onPointerDown = (e: React.PointerEvent) => {
    const t = e.target as HTMLElement;
    if (t.closest("button")) return;
    down.current = { x: e.clientX, y: e.clientY, dragging: false, onRing: !!t.closest(".ring") };
  };
  const onPointerMove = (e: React.PointerEvent) => {
    if (!hover) setHover(true);
    const d = down.current;
    if (!d || d.dragging || e.buttons !== 1) return;
    if (Math.hypot(e.clientX - d.x, e.clientY - d.y) >= 4) {
      d.dragging = true;
      startWindowDrag().catch(() => {});
    }
  };
  const onPointerUp = () => {
    const d = down.current;
    down.current = null;
    if (!d || d.dragging) return;
    if (folded) void fold(false);
    else if (d.onRing && canSwitch && platform !== "overview") setShortFor(s => (s === platform ? null : platform));
    else (onToggle ?? (() => togglePanel()))();
  };

  return (
    <div
      className={`capsule glass${hover ? " hover" : ""}${folded ? " folded" : ""}${morph ? " " + morph : ""}${stale ? " stale" : ""}${canSwitch ? " can-switch" : ""}${idle && !flashing ? " idle" : ""}`}
      data-side={side}
      data-platform={platform}
      data-level={level}
      title={lastReading?.tip}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerEnter={() => setHover(true)}
      onPointerLeave={() => setHover(false)}
      onWheel={onWheel}
    >
      <div key={flash} className={`ring${flashing ? " flash" : ""}`} aria-label={tag ? `当前显示${tag === "周" ? "本周" : tag}额度${canSwitch ? "，点一下切换" : ""}` : undefined}>
        {folded ? <Ring pct={pct == null ? null : shown} size={44} stroke={3.5} /> : <Ring pct={pct == null ? null : shown} size={40} stroke={4} />}
        <span className="ctr num">{money ? money.sym.trim() : pct == null ? "—" : Math.round(shown)}</span>
        {/* 折叠成圆点时中间放平台图标（圆环本身就是剩余比例），鼠标移上去换成数字 */}
        <span className="orb-ico"><PlatformIcon id={platform} size={22} /></span>
        {(tag || usage) && <span key={tag ?? "today"} className="ring-tag swap">{usage ? "今" : tag}</span>}
      </div>
      <div className="cap-main">
        <Slot k={ident} dir={dir} className="cap-pct num">
          {platform === "overview" ? "满格" : usage ? <>{usage.n}{usage.u && <small>{usage.u}</small>}</>
            : money ? money.sym + money.n : pct == null ? "—" : `${pct}%`}
        </Slot>
        <Slot k={ident} dir={dir} delay={40} className="cap-sub num">{sub}</Slot>
      </div>
      <Slot k={platform} dir={dir} delay={80} className="cap-logo"><PlatformIcon id={platform} size={20} /></Slot>
      <div className="cap-btns">
        <button className={`icon-btn${pinned ? " on" : ""}`} aria-pressed={pinned} aria-label="胶囊置顶" title={pinned ? "已置顶 · 点一下取消" : "未置顶 · 点一下置顶"} onClick={() => (onPin ?? setPinned)(!pinned)}><PinIcon on={pinned} /></button>
        <button className="icon-btn" title="折叠成小圆点" onClick={() => void fold(true)}><FoldIcon /></button>
      </div>
    </div>
  );
}
