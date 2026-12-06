export const MIN = 6e4;
export const HOUR = 36e5;
export const DAY = 864e5;

const WD = ["日", "一", "二", "三", "四", "五", "六"];
const p2 = (n: number) => String(n).padStart(2, "0");

/** "YYYY-MM-DD" → 本地日期中午（避免夏令时边界） */
export const parseDay = (key: string) => {
  const [y, m, d] = key.split("-").map(Number);
  return new Date(y, m - 1, d, 12);
};

export const fDate = (d: Date) => `${d.getMonth() + 1}月${d.getDate()}日 周${WD[d.getDay()]}`;
export const fMD = (d: Date) => `${d.getMonth() + 1}/${d.getDate()}`;
export const fTime = (d: Date) => `${p2(d.getHours())}:${p2(d.getMinutes())}`;

export function fDur(ms: number) {
  const m = Math.max(0, Math.round(ms / MIN));
  const d = Math.floor(m / 1440), h = Math.floor((m % 1440) / 60), mm = m % 60;
  return d ? (h ? `${d}天${h}小时` : `${d}天`) : h ? `${h}小时${mm}分` : `${mm}分`;
}

export const fAgo = (ms: number) =>
  ms < MIN ? "刚刚" : ms < HOUR ? `${Math.round(ms / MIN)} 分钟前` : ms < DAY ? `${Math.floor(ms / HOUR)} 小时前` : `${Math.floor(ms / DAY)} 天前`;

const comma = (n: number) => n.toLocaleString("en-US");

/** token 数：≥1 万亿用"万亿"，≥1 亿用"亿"，≥1 万用"万"（数字部分最多 4 位） */
export function fTok(v: number | null | undefined): { n: string; u: string } {
  if (v == null) return { n: "—", u: "" };
  if (v >= 1e12) return { n: (v / 1e12).toFixed(v >= 1e13 ? 1 : 2), u: "万亿" };
  if (v >= 1e8) return { n: (v / 1e8).toFixed(v >= 1e11 ? 0 : v >= 1e10 ? 1 : 2), u: "亿" };
  if (v >= 1e4) return { n: comma(+(v / 1e4).toFixed(v >= 1e7 ? 0 : 1)), u: "万" };
  return { n: comma(Math.round(v)), u: "" };
}

export const tokStr = (v: number | null | undefined) => {
  const t = fTok(v);
  return t.n + (t.u ? " " + t.u : "");
};

export const fUsd = (v: number | null | undefined) =>
  v == null ? "—" : "$" + v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 });

const PLANS: Record<string, string> = {
  free: "Free", plus: "Plus", pro: "Pro", prolite: "Pro Lite", max: "Max", team: "Team",
  business: "Business", enterprise: "Enterprise", edu: "Edu", ultra: "Ultra",
};
/** 套餐名：认识的直接换成正式写法；带倍数的（max 20x、pro_20x）拆开逐词首字母大写，倍数保持小写 x */
export function fPlan(p: string | null | undefined) {
  if (!p) return "—";
  const known = PLANS[p.toLowerCase()];
  if (known) return known;
  return p
    .split(/[\s_-]+/)
    .filter(Boolean)
    .map(w => (/^\d+x$/i.test(w) ? w.toLowerCase() : PLANS[w.toLowerCase()] ?? w.charAt(0).toUpperCase() + w.slice(1)))
    .join(" ");
}

const CUR: Record<string, string> = { CNY: "¥", USD: "$" };
/** 金额拆成符号和数字（大数字里符号用小一号） */
export const moneyParts = (v: number, currency: string) => ({
  sym: CUR[currency] ?? currency + " ",
  n: v.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 }),
});
export const fMoney = (v: number, currency: string) => {
  const p = moneyParts(v, currency);
  return p.sym + p.n;
};

/** 读取进度的百分比：后台给的 [已读, 总量]（Codex 首次读取按文件数、Claude 全量补读按 MB）。
 * 没有可用的量时是 null；读完之前最多 99（100 只在读完的那一刻，那时快照已经不带进度了） */
export const progressPct = (p: [number, number] | null | undefined): number | null => {
  if (!p || !(p[1] > 0) || !Number.isFinite(p[0]) || !Number.isFinite(p[1])) return null;
  return Math.max(0, Math.min(99, Math.floor((p[0] / p[1]) * 100)));
};

/** 读取进度（悬停提示用）："正在读取 42%"，没有可用的量时只说"正在读取" */
export const fProgress = (p: [number, number] | null | undefined) => {
  const n = progressPct(p);
  return n == null ? "正在读取" : `正在读取 ${n}%`;
};
