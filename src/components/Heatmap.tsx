import { useRef, type CSSProperties, type ReactNode } from "react";
import type { DayView } from "../types";
import { tokTotal } from "../lib/view";
import { fDate, fMD, parseDay, tokStr } from "../lib/format";

export type HeatMode = "day" | "week" | "cum";
const WEEKS = 26;

function levels(vals: (number | null)[]) {
  const nz = vals.filter((v): v is number => v != null && v > 0).sort((a, b) => a - b);
  const q = (k: number) => (nz.length ? nz[Math.min(nz.length - 1, Math.floor(nz.length * k))] : 0);
  const t = [q(0.25), q(0.5), q(0.75)];
  // 最多的那一格总是最亮（只有一两格有用量时，分位数会把它们都算成最暗一级）
  const top = nz[nz.length - 1] ?? 0;
  return (v: number | null) => (v == null ? "none" : v <= 0 ? "l0" : v >= top ? "l4" : v <= t[0] ? "l1" : v <= t[1] ? "l2" : v <= t[2] ? "l3" : "l4");
}

/**
 * Token 活动日历：每天 / 每周 / 累计。无记录（早于账本、未找到）是几乎透明的底格，0 用量是暗格。
 * 三种视图共用同一套格子：182 个天格和 26 个周条一直都在。每天 ↔ 累计是天格原地变色，
 * 换到每周是天格淡出、周柱在原位淡入。切换时不增删格子、高度不变，所以不会重排。
 */
export function Heatmap({ days, mode, found, name = "Codex" }: { days: DayView[]; mode: HeatMode; found: boolean; name?: string }) {
  // 每周视图下天格是看不见的：让它留着上一次的颜色，免得淡出途中又变一次色
  const base = useRef<"day" | "cum">("day");
  if (mode !== "week") base.current = mode;
  const cum = base.current === "cum";

  const byDay = new Map(days.map(d => [d.day, d]));
  const todayKey = days[days.length - 1]?.day;
  const today = todayKey ? parseDay(todayKey) : new Date();
  const dow = (today.getDay() + 6) % 7;
  const gridStart = new Date(today.getFullYear(), today.getMonth(), today.getDate() - dow - (WEEKS - 1) * 7, 12);
  const at = (i: number) => new Date(gridStart.getFullYear(), gridStart.getMonth(), gridStart.getDate() + i, 12);
  const key = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  const noRec = found ? "无记录（早于账本）" : `无记录（未找到 ${name} 数据）`;
  const tok = (v: number | null) => (v == null ? noRec : v === 0 ? "0 token" : tokStr(v) + " token");

  const labels: ReactNode[] = [];
  let lastLbl = -9;
  for (let w = 0; w < WEEKS; w++) {
    const m = at(w * 7), prev = at(w * 7 - 7);
    if ((w === 0 || m.getMonth() !== prev.getMonth()) && w - lastLbl >= 3 && w < WEEKS - 1) {
      labels.push(<span key={w} className="ml" style={{ gridColumn: w + 1, gridRow: 1 }}>{m.getMonth() + 1}月</span>);
      lastLbl = w;
    }
  }

  // 每一天：日期、是否在未来、当天用量（null = 无记录）
  const cellsData = Array.from({ length: WEEKS * 7 }, (_, i) => {
    const d = at(i), fut = d > today;
    const rec = fut ? undefined : byDay.get(key(d));
    return { d, fut, v: rec?.tok ? tokTotal(rec.tok) : null };
  });
  const past = cellsData.filter(c => !c.fut);
  const dayLv = levels(past.map(c => c.v));
  const total = past.reduce((s, c) => s + (c.v ?? 0), 0);
  let run = 0;
  const cells = cellsData.map(({ d, fut, v }, i) => {
    if (v != null) run += v;
    const cls = fut ? "future" : !cum ? dayLv(v) : v == null ? "none" : run <= 0 || total <= 0 ? "l0" : "l" + Math.max(1, Math.ceil((run / total) * 4));
    const tip = fut ? undefined : `${fDate(d)}\n${cum ? (v == null ? noRec : "截至当天累计 " + tokStr(run) + " token") : tok(v)}`;
    return <i key={i} className={`c ${cls}${key(d) === todayKey ? " today" : ""}`} style={{ gridColumn: Math.floor(i / 7) + 1, gridRow: (i % 7) + 1 }} data-tip={tip} />;
  });

  const sums = Array.from({ length: WEEKS }, (_, w) =>
    cellsData.slice(w * 7, w * 7 + 7).reduce<number | null>((s, c) => (c.v == null ? s : (s ?? 0) + c.v), null));
  const weekLv = levels(sums);
  // 每周是柱状图：柱高 = 这一周占最高那一周的比例（有用量的至少留一小截），颜色仍按分位。无记录、0 用量只留底部一小截
  // 单周特别高时封顶：刻度最多到第二高那周的 1.6 倍，超出的柱子画满（悬停里是真实数字），其余几周不被压扁
  const sorted = sums.map(s => s ?? 0).sort((a, b) => b - a);
  const maxWeek = sorted[1] > 0 ? Math.min(sorted[0], sorted[1] * 1.6) : sorted[0] ?? 0;
  const bars = sums.map((s, w) => {
    const tip = `${fMD(at(w * 7))}–${fMD(at(w * 7 + 6))}${w === WEEKS - 1 ? "（本周）" : ""}
${tok(s)}`;
    const h = s && maxWeek > 0 ? Math.min(1, Math.max(0.05, s / maxWeek)) : 0;
    return (
      <i key={w} className="wkc" style={{ gridColumn: w + 1 }} data-tip={tip}>
        <b className={`c wk ${weekLv(s)}${w === WEEKS - 1 ? " today" : ""}`} style={{ "--v": h } as CSSProperties} />
      </i>
    );
  });

  // 不放图例：颜色越亮越多；暗格和几乎看不见的格子的区别，写在"活动"标题的悬停提示里
  return (
    <div className={`heat-wrap${mode === "week" ? " by-week" : ""}`}>
      <div className="dls" aria-hidden="true"><span /><span>一</span><span /><span>三</span><span /><span>五</span><span /><span>日</span></div>
      <div className="heat">
        {labels}
        <div className="hd" aria-hidden={mode === "week" || undefined}>{cells}</div>
        <div className="hw" aria-hidden={mode !== "week" || undefined}>{bars}</div>
      </div>
    </div>
  );
}
