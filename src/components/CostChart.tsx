import { useId, useLayoutEffect, useRef, useState } from "react";
import { fDate, fUsd, parseDay } from "../lib/format";

interface Item { day: string; cost: number | null; unpriced: number; known?: boolean }

/**
 * 近 30 天每日估算成本：不画坐标轴（具体数值在每根柱子的悬停提示里）。
 * 柱子是自下而上变亮的白色渐变，今天那根用平台色。null = 无记录（不画），0 = 有记录没花（画一条底线）。
 */
export function CostChart({ items }: { items: Item[] }) {
  const ref = useRef<SVGSVGElement>(null);
  const [W, setW] = useState(300);
  const uid = useId().replace(/:/g, "");
  // 宽度在画出来之前量好（useLayoutEffect）：换页时新页第一帧就是最终的柱子，不会先按 300 宽画一帧再挪（12-06 逐帧取样发现的跳动）
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (el.clientWidth) setW(el.clientWidth);
    const ro = new ResizeObserver(() => setW(el.clientWidth || 300));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const H = 84, padT = 9, n = items.length;
  // 某一天特别高时封顶（和活动日历的每周柱一样）：刻度最多到第二高那天的 1.6 倍，超出的画满（悬停里是真实数字），其余几天不被压扁
  const sorted = items.map(x => x.cost ?? 0).sort((a, b) => b - a);
  const maxV = (sorted[1] > 0 ? Math.min(sorted[0], sorted[1] * 1.6) : sorted[0]) || 1;
  const slot = W / Math.max(1, n), bw = Math.max(3, slot * 0.62), base = H, ph = H - padT;
  return (
    <svg ref={ref} className="chart" viewBox={`0 0 ${W} ${H}`} role="img" aria-label="近 30 天每日估算成本">
      <defs>
        <linearGradient id={`b${uid}`} gradientUnits="userSpaceOnUse" x1="0" y1={H} x2="0" y2="0">
          <stop offset="0" style={{ stopColor: "var(--chart-bar)", stopOpacity: 0.1 }} />
          <stop offset="1" style={{ stopColor: "var(--chart-bar)", stopOpacity: 0.62 }} />
        </linearGradient>
        <linearGradient id={`t${uid}`} gradientUnits="userSpaceOnUse" x1="0" y1={H} x2="0" y2="0">
          <stop offset="0" style={{ stopColor: "var(--accent)", stopOpacity: 0.35 }} />
          <stop offset="1" style={{ stopColor: "var(--accent)", stopOpacity: 1 }} />
        </linearGradient>
      </defs>
      {items.map((it, i) => {
        const x = i * slot + (slot - bw) / 2;
        const last = i === n - 1;
        const tip = `${fDate(parseDay(it.day))}${last ? "（今天）" : ""}\n${it.cost == null ? (it.unpriced > 0 ? "未知（缺价模型）" : "无记录") : fUsd(it.cost) + (it.unpriced > 0 ? " + 未知（缺价模型）" : "") + "（估算）"}`;
        let mark = null;
        if (it.cost != null && it.cost > 0) {
          const h = Math.max(3, Math.min(1, it.cost / maxV) * (ph - 6)), y = base - h, r = Math.min(2.5, bw / 2, h);
          mark = (
            <>
              <path className="bar" fill={`url(#${last ? "t" : "b"}${uid})`} d={`M${x},${base}V${y + r}Q${x},${y} ${x + r},${y}H${x + bw - r}Q${x + bw},${y} ${x + bw},${y + r}V${base}Z`} />
              {it.unpriced > 0 && <circle className="unpriced" cx={x + bw / 2} cy={y - 5} r={2.2} />}
            </>
          );
        } else if (it.cost === 0) {
          mark = <rect className="zero" x={x} y={base - 1.5} width={bw} height={1.5} rx={0.75} />;
        }
        return (
          <g key={it.day}>
            {mark}
            <rect className="hit" x={i * slot} y={0} width={slot} height={H} data-tip={tip} />
          </g>
        );
      })}
    </svg>
  );
}
