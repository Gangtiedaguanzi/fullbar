// 浏览器预览用的示例数据（全部虚构，不含任何真实项目名、路径、数字）。
// 地址栏参数（各平台的档位 / 状态，全部虚构）：
// state=normal|low|critical|fiveh|reset|zero|missing|plus|pro20x|free|enterprise（Codex），
// claude=normal|pro|max5x|ultra|session|expired|login|missing|backfill（首次全量补读：额度已取到、近几天先出数），
// read=0..99：首次读取的进度百分比（state=scan、claude=scan|backfill 这些带进度的情景；Antigravity、DeepSeek 后台不给进度），
// agy=normal|free|ultra|off|cached|unsupported|missing，ds=normal|usd|empty|nokey|missing。
// zcode、minimax 可选 normal（已连接）、local（仅用量）、plan（仅订阅）、stale、scan、partial、noauth、missing。
// 欢迎页 / 设置页：welcome=1 显示欢迎页；tools=all|some|mac|loggedin（检测到的工具）；update=1 有新版本（其他取值见 mockUpdate）。
import { demoParams } from "./params";
import type { Consent, Setup, CodexSnapshot, DayView, PlatformSnapshot, QuotaSnapshot, Snapshots, SourceId, TaskModel, TaskRow, TasksData, Tok } from "../types";
import { DAY, HOUR, MIN } from "./format";
import { fromCodex, tokTotal } from "./view";
import { mapSources, PLATFORMS, sourceId, SOURCES } from "./platforms";
import v010Consent from "../consent-v010.json";
import { version as appVersion } from "../../package.json";

function rng(seed: number) {
  let a = seed;
  return () => {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const key = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const split = (total: number, cacheShare = 0.966): Tok => ({
  inp: Math.round(total * (0.996 - cacheShare)), cw: 0, cr: Math.round(total * cacheShare), out: Math.round(total * 0.004), rsn: Math.round(total * 0.0012),
});

interface Series {
  seed: number;
  /** 账本覆盖的天数（更早的是"无记录"） */
  ledger: number;
  median: number;
  activeWeekday: number;
  activeWeekend: number;
  today: number;
  /** 每百万 token 的大致价格；null = 价格未知 */
  price: number | null;
  cacheShare?: number;
  zeroLast30?: boolean;
  partialDay?: number;
  /** 单日极端高峰：[几天前, token 数] */
  spike?: [number, number];
}

/** 活动日历的形状（全情景预览用，heat=full|recent|none|spike），只作用于 Codex */
export type HeatMock = "normal" | "full" | "recent" | "none" | "spike";
const HEAT_STATES = ["normal", "full", "recent", "none", "spike"] as const;
function heatShape(o: Series, heat: HeatMock): Series {
  if (heat === "full") return { ...o, ledger: 196, activeWeekday: 1, activeWeekend: 1 };
  if (heat === "recent") return { ...o, ledger: 4 };
  if (heat === "none") return { ...o, ledger: 1, today: 0 };
  if (heat === "spike") return { ...o, spike: [9, o.median * 120] };
  return o;
}

function series(today: Date, o: Series): { days: DayView[]; all: number } {
  const days: DayView[] = [];
  const r = rng(o.seed);
  let all = 0;
  for (let i = 195; i >= 0; i--) {
    const d = new Date(today.getTime() - i * DAY);
    if (i >= o.ledger) {
      days.push({ day: key(d), tok: null, cost: null, unpriced: 0 });
      continue;
    }
    const we = d.getDay() === 0 || d.getDay() === 6;
    const g = Math.sqrt(-2 * Math.log(r() || 1e-9)) * Math.cos(2 * Math.PI * r());
    const active = r() < (we ? o.activeWeekend : o.activeWeekday);
    let tokens = active ? Math.round(Math.min(o.median * 9, Math.exp(Math.log(o.median) + g * 0.95))) : 0;
    if (i === 0) tokens = o.today;
    if (o.activeWeekday >= 1 && tokens === 0) tokens = Math.round(o.median * 0.3);
    if (o.spike && i === o.spike[0]) tokens = o.spike[1];
    if (o.zeroLast30 && i < 30) tokens = 0;
    const partial = i === o.partialDay && tokens > 0;
    all += tokens;
    const price = o.price == null ? null : o.price + r() * 0.12;
    const tok = split(tokens, o.cacheShare);
    days.push({
      day: key(d), tok,
      cost: price == null ? (tokens ? null : 0) : (tokens / 1e6) * price * (partial ? 0.8 : 1),
      unpriced: price == null ? tokTotal(tok) : partial ? Math.round(tokTotal(tok) * 0.2) : 0,
    });
  }
  return { days, all };
}

// 全情景预览加的：full 剩余 98%，out 用完，soon 快重置，stale 额度记录 13 小时前（待刷新），scan 首次读取中，huge 极端数字
export type MockState = "normal" | "low" | "critical" | "fiveh" | "reset" | "zero" | "missing" | "plus" | "pro20x" | "free" | "enterprise" | "full" | "out" | "soon" | "stale" | "scan" | "start" | "huge";
export const CODEX_STATES = ["normal", "low", "critical", "fiveh", "reset", "zero", "missing", "plus", "pro20x", "free", "enterprise", "full", "out", "soon", "stale", "scan", "start", "huge"] as const;

/** 首次读取中：还没有账本、没有额度 */
const noDays = (today: Date) => series(today, { seed: 1, ledger: 0, median: 1, activeWeekday: 0, activeWeekend: 0, today: 0, price: 1 }).days;

export function mockSnapshot(state: MockState = "normal", now = Date.now(), heat: HeatMock = "normal"): CodexSnapshot {
  const today = new Date(now);
  today.setHours(12, 0, 0, 0);
  const base: CodexSnapshot = {
    status: "ready", homeLabel: "~/.codex", progress: null, scannedAtMs: now - 3 * MIN, failedFiles: 0,
    quota: null, latestModel: null, coverageStart: null, today: key(today), days: [], cumulative: null, priceCheckedAt: "2026-11-17",
  };
  // start：刚启动、首次安装还没有账本，后台还没发出第一轮进度
  if (state === "start") return { ...base, status: "starting", scannedAtMs: null, days: noDays(today) };
  if (state === "scan") return { ...base, status: "scanning", progress: [37, 214], scannedAtMs: null, days: noDays(today) };
  const huge = state === "huge";
  const shape = heatShape({ seed: 424242, ledger: state === "missing" ? 0 : 120, median: huge ? 2.6e9 : 2.4e7, activeWeekday: 0.8, activeWeekend: 0.42, today: huge ? 14_283_906_112 : 86_412_530, price: huge ? 3.4 : 0.3, zeroLast30: state === "zero", partialDay: 9 }, heat);
  const LEDGER = shape.ledger;
  const { days, all } = series(today, shape);
  if (state === "missing") return { ...base, status: "missing", days };
  const weekly = (used: number, resetsAtMs: number) => ({ usedPercent: used, windowMinutes: 10080, resetsAtMs });
  const q = (primary: QuotaSnapshot["primary"], secondary: QuotaSnapshot["secondary"], observedMs: number, planType = "pro", credits: number | null = 1250.5): QuotaSnapshot =>
    ({ observedMs, primary, secondary, planType, creditsBalance: credits, hasCredits: credits != null, unlimitedCredits: false });
  const fiveHour = (used: number) => ({ usedPercent: used, windowMinutes: 300, resetsAtMs: now + 2 * HOUR + 13 * MIN });
  // 企业版之类的没有额度窗口：日志里没有 rate_limits
  if (state === "enterprise") return { ...base, quota: null, latestModel: "gpt-6.2-sol", coverageStart: key(new Date(today.getTime() - (LEDGER - 1) * DAY)), days, cumulative: { tok: split(all), sinceMs: today.getTime() - (LEDGER - 1) * DAY, threads: 48 } };
  const quota: Record<Exclude<MockState, "missing" | "enterprise" | "scan" | "start">, QuotaSnapshot> = {
    normal: q(weekly(38, now + 5 * DAY + 17 * HOUR + 3 * MIN), null, now - 121 * MIN),
    low: q(weekly(71, now + 2 * DAY + 9 * HOUR), null, now - 18 * MIN),
    critical: q(weekly(91, now + 1 * DAY + 3 * HOUR), null, now - 4 * MIN),
    fiveh: q({ usedPercent: 16, windowMinutes: 300, resetsAtMs: now + 2 * HOUR + 13 * MIN }, weekly(38, now + 5 * DAY + 17 * HOUR), now - 6 * MIN),
    reset: q(weekly(71, now - 5 * HOUR - 12 * MIN), null, now - 3 * DAY - 4 * HOUR),
    zero: q(weekly(12, now - 27 * DAY), null, now - 34 * DAY),
    // 档位：Plus 有 5 小时 + 每周；Pro 20x 只有每周；Free 只有每周、没有积分
    plus: q(fiveHour(64), weekly(41, now + 4 * DAY + 2 * HOUR), now - 9 * MIN, "plus", null),
    pro20x: q(weekly(12, now + 6 * DAY + 1 * HOUR), null, now - 30 * MIN, "pro_20x", 5000),
    free: q(weekly(83, now + 3 * DAY), null, now - 2 * HOUR, "free", null),
    // 额度高低：Plus（5 小时 + 每周）方便同时看两条
    full: q(fiveHour(0), weekly(2, now + 6 * DAY + 20 * HOUR), now - 5 * MIN, "plus", null),
    out: q({ ...fiveHour(100), resetsAtMs: now + 47 * MIN }, weekly(100, now + 2 * DAY + 7 * HOUR), now - 2 * MIN, "plus", null),
    soon: q({ ...fiveHour(96), resetsAtMs: now + 3 * MIN }, weekly(88, now + 11 * MIN), now - 1 * MIN, "plus", null),
    stale: q(weekly(38, now + 4 * DAY + 2 * HOUR), null, now - 13 * HOUR - 20 * MIN),
    huge: q(fiveHour(37), weekly(64, now + 3 * DAY), now - 7 * MIN, "enterprise_business_premium_annual_seat", 1_234_567.89),
  };
  return {
    ...base,
    quota: quota[state as keyof typeof quota],
    latestModel: huge ? "gpt-6.2-sol-codex-max-xhigh-preview-2026-11-20" : "gpt-6.2-sol",
    coverageStart: key(new Date(today.getTime() - (LEDGER - 1) * DAY)),
    days,
    cumulative: { tok: split(all), sinceMs: today.getTime() - (LEDGER - 1) * DAY, threads: 48 },
  };
}

// 各平台通用（全情景预览加的）：scan 首次读取中，noauth 用户没授权（未开启）
export type ClaudeMock = "normal" | "pro" | "max5x" | "ultra" | "session" | "expired" | "login" | "missing" | "full" | "out" | "soon" | "error" | "huge" | "scan" | "noauth" | "backfill";
export const CLAUDE_STATES = ["normal", "pro", "max5x", "ultra", "session", "expired", "login", "missing", "full", "out", "soon", "error", "huge", "scan", "noauth", "backfill"] as const;
export const AGY_STATES = ["normal", "free", "ultra", "off", "cached", "unsupported", "missing", "error", "scan", "noauth"] as const;
export type AgyMock = typeof AGY_STATES[number];
// keyonly：只填了 API key、没装 DeepSeek Harness（本机没有记录，只有余额）
export type DsMock = "normal" | "usd" | "empty" | "low" | "nokey" | "missing" | "scan" | "noauth" | "keyonly";
export const DS_STATES = ["normal", "usd", "empty", "low", "nokey", "missing", "scan", "noauth", "keyonly"] as const;

/** 没授权读本机记录（设置里关着） */
const offSnap = (s: PlatformSnapshot, today: Date): PlatformSnapshot => ({ ...s, status: "off", quotaState: "off", quotaObservedMs: null, scannedAtMs: null, days: noDays(today) });
/** 首次读取中：还没有账本，额度正在取。progress 和后台一致：Claude 按 MB，Antigravity / DeepSeek 没有（null） */
const scanSnap = (s: PlatformSnapshot, today: Date, progress: [number, number] | null): PlatformSnapshot => ({ ...s, status: "scanning", progress, quotaState: "loading", quotaObservedMs: null, scannedAtMs: null, days: noDays(today) });

function blank(platform: PlatformSnapshot["platform"], homeLabel: string, today: Date, now: number): PlatformSnapshot {
  return {
    platform, status: "ready", homeLabel, progress: null, scannedAtMs: now - 3 * MIN, failedFiles: 0,
    quotaState: "ok", quotaObservedMs: now - 4 * MIN, limits: [], plan: null, credits: null, unlimitedCredits: false, balance: null,
    latestModel: null, coverageStart: null, today: key(today), days: [], cumulative: null, priceCheckedAt: "2026-11-30",
  };
}

function withSeries(s: PlatformSnapshot, today: Date, o: Series, threads: number): PlatformSnapshot {
  const { days, all } = series(today, o);
  const start = new Date(today.getTime() - (o.ledger - 1) * DAY);
  return { ...s, days, coverageStart: key(start), cumulative: { tok: split(all, o.cacheShare), sinceMs: start.getTime(), threads } };
}

export function mockClaude(state: ClaudeMock = "normal", now = Date.now()): PlatformSnapshot {
  const today = new Date(now);
  today.setHours(12, 0, 0, 0);
  const s = blank("claude", "~/.claude", today, now);
  if (state === "missing") return { ...s, status: "missing", quotaState: "login", days: series(today, { seed: 7, ledger: 0, median: 1, activeWeekday: 0, activeWeekend: 0, today: 0, price: 1 }).days };
  if (state === "noauth") return offSnap(s, today);
  if (state === "scan") return scanSnap(s, today, [160, 3818]);
  // 首次全量补读（真实情况）：从新到旧读，额度先取到，读完的近几天先出数，累计最后才全；按 MB 算进度
  if (state === "backfill") {
    const b = withSeries({ ...s, plan: "max 20x", latestModel: "claude-opus-5-5" }, today,
      { seed: 99173, ledger: 9, median: 2.1e8, activeWeekday: 0.85, activeWeekend: 0.5, today: 143_280_114, price: 0.62, cacheShare: 0.982, partialDay: -1 }, 0);
    const wk = now + 3 * DAY + 4 * HOUR + 20 * MIN;
    return { ...b, status: "scanning", progress: [1603, 3818], scannedAtMs: null,
      limits: [{ id: "seven_day", label: "本周", usedPercent: 46, windowMinutes: 10080, resetsAtMs: wk }, { id: "five_hour", label: "5 小时", usedPercent: 22, windowMinutes: 300, resetsAtMs: now + 2 * HOUR + 41 * MIN }] };
  }
  const huge = state === "huge";
  const plan = huge ? "max 20x · enterprise annual seat (team premium)" : { pro: "pro", max5x: "max 5x", ultra: "ultra", session: "team" }[state as string] ?? "max 20x";
  const base = withSeries({ ...s, plan, latestModel: huge ? "claude-opus-5-5-20261120-extended-thinking-1m-preview" : "claude-opus-5-5" }, today,
    { seed: 99173, ledger: huge ? 180 : 52, median: huge ? 6.5e9 : 2.1e8, activeWeekday: 0.85, activeWeekend: 0.5, today: huge ? 31_906_442_870 : 143_280_114, price: huge ? 1.9 : 0.62, cacheShare: 0.982, partialDay: -1 }, huge ? 98_765 : 61);
  if (state === "login") return { ...base, plan: null, quotaState: "login", quotaObservedMs: null };
  const wk = now + 3 * DAY + 4 * HOUR + 20 * MIN;
  const weekAll = (used: number) => ({ id: "seven_day", label: "本周", usedPercent: used, windowMinutes: 10080, resetsAtMs: wk });
  const session = (used: number) => ({ id: "five_hour", label: "5 小时", usedPercent: used, windowMinutes: 300, resetsAtMs: now + 2 * HOUR + 41 * MIN });
  const model = (name: string, used: number) => ({ id: `seven_day_${name.toLowerCase()}`, label: `${name} 本周`, usedPercent: used, windowMinutes: 10080, resetsAtMs: wk });
  // 档位：Pro 只有 5 小时 + 本周；Max 再加按模型的周限额（接口给哪个模型就显示哪个）；最高档没有 5 小时；有的档只有 5 小时
  const limits = {
    pro: [weekAll(58), session(35)],
    max5x: [weekAll(46), session(22), model("Fable", 63)],
    ultra: [weekAll(18), model("Fable", 24), model("Opus", 9)],
    session: [session(71)],
    full: [weekAll(1), session(0), model("Fable", 3)],
    out: [weekAll(100), { ...session(100), resetsAtMs: now + 52 * MIN }, model("Fable", 100)],
    soon: [{ ...weekAll(91), resetsAtMs: now + 14 * MIN }, { ...session(97), resetsAtMs: now + 2 * MIN }, { ...model("Fable", 99), resetsAtMs: now + 14 * MIN }],
    huge: [weekAll(46), session(22), model("Fable", 63), model("Opus", 12)],
  }[state as string] ?? [weekAll(46), session(22), model("Fable", 63)];
  // 读取出错：后台保留上一次的额度，只改状态
  if (state === "error") return { ...base, quotaState: "error", quotaObservedMs: now - 47 * MIN, limits };
  // 令牌过期：照旧显示 5 小时前记下的额度；5 小时窗口的重置时间已过，按已重置算
  if (state === "expired") return { ...base, quotaState: "expired", quotaObservedMs: now - 5 * HOUR, limits: [weekAll(46), { ...session(22), resetsAtMs: now - HOUR }, model("Fable", 63)] };
  return { ...base, limits };
}

export function mockAgy(state: AgyMock = "normal", now = Date.now()): PlatformSnapshot {
  const today = new Date(now);
  today.setHours(12, 0, 0, 0);
  const s = blank("agy", "~/.gemini/antigravity", today, now);
  if (state === "missing") return { ...s, status: "missing", quotaState: "not-running", days: series(today, { seed: 3, ledger: 0, median: 1, activeWeekday: 0, activeWeekend: 0, today: 0, price: 1 }).days };
  if (state === "noauth") return offSnap(s, today);
  if (state === "scan") return scanSnap(s, today, null);
  const base = withSeries({ ...s, plan: "Google AI Pro", latestModel: "gemini-4-neon-high" }, today,
    { seed: 5150, ledger: 10, median: 4.8e7, activeWeekday: 0.9, activeWeekend: 0.6, today: 18_532_906, price: 0.42, cacheShare: 0.9, partialDay: 4 }, 37);
  if (state === "off") return { ...base, quotaState: "not-running", quotaObservedMs: null };
  // 额度汇总里 Gemini 组的窗口：Pro / Ultra 有本周 + 5 小时；免费档只有 5 小时
  const gWeek = (used: number) => ({ id: "weekly", label: "本周", usedPercent: used, windowMinutes: 10080, resetsAtMs: now + 3 * DAY + 6 * HOUR });
  const g5h = (used: number) => ({ id: "five_hour", label: "5 小时", usedPercent: used, windowMinutes: 300, resetsAtMs: now + 42 * MIN });
  if (state === "cached") return {
    ...base, quotaState: "not-running", quotaObservedMs: now - DAY,
    limits: [gWeek(31), { ...g5h(12), resetsAtMs: now - 20 * HOUR }],
  };
  if (state === "free") return { ...base, plan: "Free", limits: [g5h(61)] };
  if (state === "ultra") return { ...base, plan: "Ultra", limits: [gWeek(7), g5h(2)] };
  if (state === "unsupported") return { ...base, quotaState: "unsupported", quotaObservedMs: null };
  if (state === "error") return { ...base, quotaState: "error", quotaObservedMs: null };
  return {
    ...base,
    limits: [gWeek(81), g5h(7),
      { ...gWeek(37), id: "agy_pool_Claude/GPT_weekly", label: "Claude/GPT 本周" },
      { ...g5h(88), id: "agy_pool_Claude/GPT_five_hour", label: "Claude/GPT 5 小时" }],
  };
}

export function mockDs(state: DsMock = "normal", now = Date.now()): PlatformSnapshot {
  const today = new Date(now);
  today.setHours(12, 0, 0, 0);
  const s = blank("ds", "~/.dsh", today, now);
  if (state === "missing") return { ...s, status: "missing", quotaState: "no-key", days: series(today, { seed: 11, ledger: 0, median: 1, activeWeekday: 0, activeWeekend: 0, today: 0, price: 1 }).days };
  if (state === "noauth") return offSnap(s, today);
  if (state === "scan") return scanSnap(s, today, null);
  if (state === "keyonly") return { ...s, status: "missing", quotaObservedMs: now - 6 * MIN, keySaved: true, keySource: "keyring", balance: { amount: 48.2, currency: "CNY", granted: 10, toppedUp: 38.2 }, days: noDays(today) };
  const base = withSeries({ ...s, latestModel: "deepseek-flash", quotaObservedMs: now - 12 * MIN }, today,
    { seed: 2718, ledger: 24, median: 9e6, activeWeekday: 0.3, activeWeekend: 0.15, today: 0, price: 0.02, cacheShare: 0.97 }, 18);
  if (state === "nokey") return { ...base, quotaState: "no-key", quotaObservedMs: null, keySaved: false };
  if (state === "usd") return { ...base, keySaved: true, keySource: "keyring", balance: { amount: 3.2, currency: "USD", granted: 3.2, toppedUp: 0 } };
  if (state === "low") return { ...base, keySaved: true, keySource: "keyring", balance: { amount: 0.42, currency: "CNY", granted: 0, toppedUp: 0.42 } };
  if (state === "empty") return { ...base, keySaved: true, keySource: "keyring", balance: { amount: 0, currency: "CNY", granted: 0, toppedUp: 0 } };
  return { ...base, keySaved: true, balance: { amount: 23.5, currency: "CNY", granted: 0, toppedUp: 23.5 } };
}

const pick = <T extends string>(q: URLSearchParams, k: string, opts: readonly T[], d: T): T => opts.find(x => x === q.get(k)) ?? d;

/** read=NN：把带进度的情景改成读到 NN%（总量不变） */
function withRead(s: PlatformSnapshot, q: URLSearchParams): PlatformSnapshot {
  const r = Number(q.get("read"));
  if (!q.has("read") || !Number.isFinite(r) || !s.progress) return s;
  const total = s.progress[1];
  // 向上取整：界面向下取整后正好是 NN
  return { ...s, progress: [Math.ceil((total * Math.min(100, Math.max(0, r))) / 100), total] };
}

// 每个读取器对应一组虚构样例。展示顺序和遍历范围始终取自登记表。
interface Sample {
  snapshot: (q: URLSearchParams, now: number) => PlatformSnapshot;
  models: [string, number][];
  scale: number;
  count: number;
  many: number;
  since: number;
}

// 浏览器示例：?grok=normal 已授权，?new=grok 初次发现，默认未装。
function grokInstalled(q: URLSearchParams) {
  return q.get("new") === "grok" || (q.has("grok") && q.get("grok") !== "missing");
}

function buddyInstalled(q: URLSearchParams) {
  return q.get("new") === "workbuddy" || (q.has("workbuddy") && q.get("workbuddy") !== "missing");
}

function agentInstalled(q: URLSearchParams, id: "minimax" | "zcode") {
  return q.get("new") === id || (q.has(id) && !["missing", "plan"].includes(q.get(id)!));
}
function nativeAgent(id: "minimax" | "zcode"): Sample {
  const glm = id === "zcode";
  const model = glm ? "glm-5" : "MiniMax-M2";
  return {
    snapshot: (q, now) => {
      const date = new Date(now);
      date.setHours(12, 0, 0, 0);
      const s = blank(id, glm ? "~/.zcode/cli/db/db.sqlite" : "~/.minimax/v2/sqlite/runtime-state.sqlite", date, now);
      s.quotaState = "unsupported";
      s.quotaObservedMs = null;
      if (!agentInstalled(q, id)) return { ...s, status: "missing", days: noDays(date) };
      if (q.get(id) === "noauth") return offSnap(s, date);
      if (q.get(id) === "scan") return scanSnap(s, date, null);
      if (q.get(id) === "partial") s.status = "partial";
      s.latestModel = model;
      return withSeries(s, date, { seed: glm ? 731 : 983, ledger: 42, median: 5e5, activeWeekday: .84,
        activeWeekend: .36, today: glm ? 824300 : 317800, price: null, cacheShare: glm ? .72 : .67 }, glm ? 14 : 9);
    },
    models: [[model, 0]], scale: 9e5, count: glm ? 14 : 9, many: 80, since: 42,
  };
}

const SAMPLES: Record<SourceId, Sample> = {
  zcode: nativeAgent("zcode"),
  minimax: nativeAgent("minimax"),
  codex: {
    snapshot: (q, now) => withRead(fromCodex(mockSnapshot(pick(q, "state", CODEX_STATES, "normal"), now, pick(q, "heat", HEAT_STATES, "normal")), now), q),
    models: [["gpt-6.2-sol", 1.6], ["gpt-6.2-astra", 0.5]],
    scale: 2.2e7, count: 22, many: 260, since: 38,
  },
  claude: {
    snapshot: (q, now) => withRead(mockClaude(pick(q, "claude", CLAUDE_STATES, "normal"), now), q),
    models: [["claude-opus-5-5", 1.9], ["claude-sonnet-5-5", 0.8], ["claude-haiku-5-5", 0.2]],
    scale: 6e7, count: 34, many: 410, since: 29,
  },
  agy: {
    snapshot: (q, now) => mockAgy(pick(q, "agy", AGY_STATES, "normal"), now),
    models: [["gemini-4-neon", 0.9], ["gemini-4-carbon", 0.3]],
    scale: 1.2e7, count: 9, many: 95, since: 40,
  },
  ds: {
    snapshot: (q, now) => mockDs(pick(q, "ds", DS_STATES, "normal"), now),
    models: [["deepseek-flash", 0.12], ["deepseek-v4-pro", 0.5]],
    scale: 3e6, count: 7, many: 60, since: 17,
  },
  grok: {
    snapshot: (q, now) => {
      const today = new Date(now);
      today.setHours(12, 0, 0, 0);
      const s = blank("grok", "~/.grok/sessions", today, now);
      s.quotaObservedMs = null;
      s.quotaState = "unsupported";
      if (!grokInstalled(q)) return { ...s, status: "missing", days: noDays(today) };
      if (q.get("grok") === "noauth") return offSnap(s, today);
      if (q.get("grok") === "scan") return scanSnap(s, today, null);
      s.latestModel = "grok-build";
      if (q.get("grok") === "partial") s.status = "partial";
      return withSeries(s, today, { seed: 27, ledger: 42, median: 700000, activeWeekday: .8, activeWeekend: .3,
        today: 523140, price: q.get("grok") === "unknown" ? null : .6 }, 11);
    },
    models: [["grok-build", .6]], scale: 2e6, count: 11, many: 90, since: 42,
  },
  workbuddy: {
    snapshot: (q, now) => {
      const today = new Date(now);
      today.setHours(12, 0, 0, 0);
      const s = blank("workbuddy", "~/.workbuddy/projects", today, now);
      s.quotaObservedMs = null;
      s.quotaState = "unsupported";
      if (!buddyInstalled(q)) return { ...s, status: "missing", days: noDays(today) };
      if (q.get("workbuddy") === "noauth") return offSnap(s, today);
      if (q.get("workbuddy") === "scan") return scanSnap(s, today, null);
      if (q.get("workbuddy") === "partial") s.status = "partial";
      s.latestModel = "glm-5";
      return withSeries(s, today, { seed: 43, ledger: 36, median: 820000, activeWeekday: .77, activeWeekend: .4,
        today: 358620, price: null, cacheShare: .64 }, 12);
    },
    models: [["glm-5", 0], ["MiniMax-M2", 0]], scale: 1e6, count: 12, many: 60, since: 36,
  },
};

export function mockSnapshots(q = demoParams(), now = Date.now()): Snapshots {
  return mapSources(id => SAMPLES[id].snapshot(q, now));
}

// ---------- 任务页示例数据（项目名、id 全部虚构） ----------
const PROJECTS = ["demo-app", "notes-site", "data-pipeline", "photo-tools", "blog", "api-gateway", "ml-playground", "cli-helper", "", "design-kit"];
const stateKey = (id: SourceId) => id === "codex" ? "state" : id;
const param = (q: URLSearchParams, id: SourceId) => q.get(stateKey(id));

/** noauth 只设置示例的初始授权，之后在设置中开启时仍能显示样本。 */
export function demoDataParams() {
  const q = demoParams();
  for (const id of SOURCES) if (param(q, id) === "noauth") q.set(stateKey(id), "normal");
  return q;
}
const noTasks = (q: URLSearchParams, p: SourceId) => ["missing", "noauth", "scan", "start", "keyonly", "backfill"].includes(param(q, p) ?? "");
const LONG_PROJECT = "an-extremely-long-project-folder-name-for-overflow-checks-2026";

/** tasks=many：每个平台几百个任务、个别项目名很长，Codex / Claude 是 huge 时 token 也放大 */
export function mockTasks(now = Date.now(), q = demoParams()): TasksData {
  const r = rng(77);
  const hex = () => Array.from({ length: 32 }, () => "0123456789abcdef"[Math.floor(r() * 16)]).join("");
  const tasks: TaskRow[] = [];
  const many = q.get("tasks") === "many";
  for (const p of SOURCES) {
    if ((p === "zcode" || p === "minimax") && !agentInstalled(q, p)) continue;
    if (noTasks(q, p) || (p === "grok" && !grokInstalled(q)) || (p === "workbuddy" && !buddyInstalled(q))) continue;
    const sample = SAMPLES[p];
    const scale = sample.scale * (param(q, p) === "huge" ? 400 : 1);
    for (let i = 0; i < (many ? sample.many : sample.count); i++) {
      const start = now - Math.pow(r(), 1.6) * 40 * DAY - r() * 3 * HOUR;
      const dur = (0.1 + r() * r() * 30) * HOUR;
      const big = scale * Math.pow(r(), 2.2) * (r() < 0.08 ? 12 : 1) + 2e5;
      const ms = sample.models;
      const n = r() < 0.55 ? 1 : Math.min(ms.length, 2 + (r() < 0.3 ? 1 : 0));
      let left = big;
      const models: TaskModel[] = ms.slice(0, n).map(([model, price], k) => {
        const part = k === n - 1 ? left : left * (0.55 + r() * 0.35);
        left -= part;
        const tok = split(Math.round(part), p === "ds" ? 0.9 : 0.95);
        const priced = p !== "workbuddy" && p !== "zcode" && p !== "minimax" && !(p === "agy" && model === "gemini-4-carbon") && !(p === "grok" && q.get("grok") === "unknown");
        return { model, tok, cost: priced ? (part / 1e6) * price : 0, unpriced: priced ? 0 : tokTotal(tok) };
      });
      const id = hex(), project = many && i % 37 === 3 ? LONG_PROJECT : PROJECTS[Math.floor(r() * PROJECTS.length)];
      tasks.push({ platform: p, id, project: p === "grok" ? "" : project, firstMs: start, lastMs: Math.min(now - 2 * MIN, start + dur), models });
    }
  }
  const d = (n: number) => key(new Date(now - n * DAY));
  return { tasks, since: mapSources(id => d(SAMPLES[id].since)) };
}

/** update=1 有新版本；update=checking | latest | unreachable | failed | move | downloading 是设置页"版本"一行的其他样子 */
function mockUpdate(p: string | null): Setup["update"] {
  if (p === null) return { state: "idle", version: null };
  if (p === "checking" || p === "latest" || p === "unreachable") return { state: p, version: null };
  if (p === "failed" || p === "move" || p === "downloading") return { state: p, version: appVersion };
  return { state: "available", version: appVersion };
}

// 和后端一样，只有 0.1.0 已有的开关预选。新增平台默认不授权。
const DEFAULTS: Consent = { ...mapSources(() => false), ...v010Consent };

/** 欢迎页 / 设置页的示例：检测到的工具、授权、版本（全部虚构） */
export function mockSetup(): Setup {
  const q = demoParams();
  const t = q.get("tools") ?? "all";
  const tools = {
    ...mapSources(id => t !== "some" || id === "codex" || id === "claude"),
    grok: t !== "some" && grokInstalled(q),
    workbuddy: t !== "some" && buddyInstalled(q),
    zcode: t !== "some" && agentInstalled(q, "zcode"),
    minimax: t !== "some" && agentInstalled(q, "minimax"),
    claudeCli: t !== "some",
    claudeLogin: t === "mac" ? null : t === "loggedin",
    dsHarnessKey: t !== "some",
  };
  const pending = sourceId(q.get("new"));
  const pendingPlatforms = pending && tools[pending] && !q.has("welcome") ? [pending] : [];
  const defaults = { ...DEFAULTS };
  for (const id of SOURCES) {
    if (!tools[id] || pendingPlatforms.includes(id) || param(q, id) === "noauth") {
      defaults[id] = false;
      const quota = PLATFORMS[id].quota;
      if (quota) defaults[quota] = false;
      if (id === "ds") defaults.dsHarnessKey = false;
    }
  }
  const update = mockUpdate(q.get("update"));
  return {
    pendingPlatforms,
    consent: q.has("welcome") ? null : { ...defaults, dsHarnessKey: false,
      zcode: tools.zcode && pending !== "zcode" && q.get("zcode") !== "noauth",
      minimax: tools.minimax && pending !== "minimax" && q.get("minimax") !== "noauth",
      workbuddy: tools.workbuddy && pending !== "workbuddy" && q.get("workbuddy") !== "noauth",
      grok: tools.grok && pending !== "grok" && q.get("grok") !== "noauth" },
    defaults,
    tools,
    autostart: !q.has("welcome"),
    claudeRenew: true,
    connect: "idle",
    version: update.version ? "0.1.0" : appVersion,
    update,
  };
}
