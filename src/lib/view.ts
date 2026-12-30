import { fMD, fTime, progressPct } from "./format";
import { quotaPace } from "./insights";
import { mapSources, PLATFORMS, SOURCES } from "./platforms";
import type { Consent } from "../types";
import type { Balance, CodexSnapshot, DayView, Limit, PlatformId, PlatformSnapshot, QuotaState, RateWindow, Snapshots, SourceId, Tok } from "../types";

export const tokTotal = (t: Tok) => t.inp + t.cw + t.cr + t.out;
const zero = (): Tok => ({ inp: 0, cw: 0, cr: 0, out: 0, rsn: 0 });
const addTok = (a: Tok, b: Tok) => {
  if (b.inp + b.cw + b.cr > 0) a.cacheMissing = (a.cacheMissing ?? 0) | (b.cacheMissing ?? 0);
  a.inp += b.inp; a.cw += b.cw; a.cr += b.cr; a.out += b.out; a.rsn += b.rsn;
  return a;
};

export interface WindowView {
  remaining: number;
  used: number;
  /** 过了重置时间：推断已重置、剩余 100%，新的重置时间要等下次取到 */
  inferred: boolean;
  resetsAtMs: number | null;
  leftMs: number | null;
  windowMinutes: number | null;
}

export interface LimitView extends WindowView {
  id: string;
  label: string;
  pace?: ReturnType<typeof quotaPace>;
}

/** 电量式分级：≥40% 充足（绿），20%–39% 偏紧（黄），<20% 告急（红）。颜色总配文字，不单靠颜色。 */
export type QuotaLevel = "ok" | "low" | "critical";
export const quotaLevel = (remaining: number): QuotaLevel => (remaining >= 40 ? "ok" : remaining >= 20 ? "low" : "critical");
export const QUOTA_LEVEL_LABEL: Record<QuotaLevel, string> = { ok: "充足", low: "偏紧", critical: "告急" };

/** 额度来源状态词（界面上只放这几个字，解释放悬停提示） */
export const QUOTA_STATE_LABEL: Record<QuotaState, string> = {
  ok: "", loading: "读取中", waiting: "待刷新", login: "未登录", expired: "需重新登录", "not-running": "未运行", "no-key": "未设置", unsupported: "取不到", error: "暂时取不到", off: "未开启",
};
/** 状态词按平台微调：DeepSeek 的"过期"其实是 key 无效 */
/** Claude 的"过期"：令牌过期但登录还在，用一次 Claude Code 就会刷新，所以叫"待刷新"而不是"需重新登录" */
/** Codex 的"过期"：日志里的额度记录太旧（见 CODEX_QUOTA_STALE_MS），在这台电脑上用一次 Codex 才会刷新
 *  （云端任务、ChatGPT 网页 / 手机、别的电脑上用的不写这台电脑的日志） */
export const stateLabel = (id: PlatformId, s: QuotaState) =>
  (id === "zcode" || id === "minimax") && s === "ok" ? "不限" : id === "ds" && s === "expired" ? "key 无效" : (id === "claude" || id === "codex") && s === "expired" ? "待刷新" : QUOTA_STATE_LABEL[s];

/** Codex 额度记录超过这么久没更新就标"待刷新"：日志只在这台电脑用 Codex 时更新，别处用掉的看不到。和后端 codex/mod.rs 的 QUOTA_STALE_MS 一致 */
export const CODEX_QUOTA_STALE_MS = 12 * 3_600_000;

/** Codex 额度"待刷新"时说清楚哪里用才算：只认这台电脑上本地运行的 Codex 写的日志 */
export const CODEX_REFRESH_HOW = "在这台电脑上用一次 Codex 才会刷新";
export const CODEX_REFRESH_TIP = CODEX_REFRESH_HOW + "\n云端任务、网页、手机和别的电脑上用的这里看不到";

export const QUOTA_STATE_TIP: Partial<Record<SourceId, Partial<Record<QuotaState, string>>>> = {
  codex: {
    expired: "额度记录不是最新的\n" + CODEX_REFRESH_TIP,
  },
  claude: {
    login: "没有找到 Claude Code 的登录信息\n点“连接”，在浏览器里登录一次",
    off: "没有授权查 Claude 额度\n在设置里打开",
    waiting: "等待下次查询额度\n稍后再打开面板，手动刷新只核对本机套餐和用量",
    expired: "登录令牌已过期\n用一次 Claude Code 就会刷新",
    error: "暂时连不上 Anthropic 官方接口，稍后自动重试",
  },
  agy: {
    waiting: "等待本机服务更新额度",
    "not-running": "Antigravity 没有在运行\n打开 Antigravity 后显示额度（只连本机）",
    unsupported: "这一版 Antigravity 暂不支持读取额度\n用量统计不受影响，不用重试",
    login: "Antigravity 没有登录",
    error: "Antigravity 本机服务暂时没有响应",
    off: "没有授权查 Antigravity 额度\n在设置里打开",
  },
  ds: {
    "no-key": "粘贴 DeepSeek API key 后显示余额\nkey 只存在系统凭据管理器里",
    off: "没有授权查 DeepSeek 余额\n在设置里打开",
    expired: "API key 无效或已被删除",
    error: "暂时连不上 DeepSeek 官方接口，稍后自动重试",
  },
};

export function windowView(w: RateWindow | null | undefined, now: number): WindowView | null {
  if (!w) return null;
  if (w.resetsAtMs != null && w.resetsAtMs <= now) {
    return { remaining: 100, used: 0, inferred: true, resetsAtMs: w.resetsAtMs, leftMs: null, windowMinutes: w.windowMinutes };
  }
  const used = Math.min(100, Math.max(0, Math.round(w.usedPercent)));
  return {
    remaining: 100 - used, used, inferred: false, resetsAtMs: w.resetsAtMs,
    leftMs: w.resetsAtMs == null ? null : w.resetsAtMs - now, windowMinutes: w.windowMinutes,
  };
}

const limitView = (l: Limit, now: number): LimitView => ({ ...windowView(l, now)!, id: l.id, label: l.label });

/** 窗口长度 → 名字：10080 → 本周，300 → 5 小时 */
export const windowLabel = (min: number | null) =>
  min == null ? "额度" : min >= 7 * 1440 ? "本周" : min >= 1440 ? `${Math.round(min / 1440)} 天` : `${Math.round(min / 60)} 小时`;

/** Codex 快照 → 统一快照（示例数据用；和后端 codex::build_snapshot 一致）。周窗口和短窗口按长度认，不按 primary / secondary 位置认。 */
export function fromCodex(s: CodexSnapshot, now = Date.now()): PlatformSnapshot {
  const ws = [s.quota?.primary, s.quota?.secondary].filter((w): w is RateWindow => !!w);
  const limits: Limit[] = ws
    .map(w => ({ ...w, id: (w.windowMinutes ?? 0) >= 7 * 1440 ? "weekly" : "short", label: windowLabel(w.windowMinutes) }))
    .sort((a, b) => (b.windowMinutes ?? 0) - (a.windowMinutes ?? 0));
  return {
    platform: "codex", status: s.status, homeLabel: s.homeLabel, progress: s.progress, scannedAtMs: s.scannedAtMs, failedFiles: s.failedFiles,
    quotaState: !s.quota ? "loading" : now - s.quota.observedMs > CODEX_QUOTA_STALE_MS ? "expired" : "ok", quotaObservedMs: s.quota?.observedMs ?? null, limits,
    plan: s.quota?.planType ?? null, credits: s.quota?.creditsBalance ?? null, unlimitedCredits: !!s.quota?.unlimitedCredits, balance: null,
    latestModel: s.latestModel, coverageStart: s.coverageStart, today: s.today, days: s.days, cumulative: s.cumulative, priceCheckedAt: s.priceCheckedAt,
  };
}

export interface PlatformView {
  id: PlatformId;
  balanceOnly?: boolean;
  /** 用户没授权读这个平台的本机记录（欢迎页 / 设置里关着） */
  off: boolean;
  found: boolean;
  scanning: boolean;
  progress: [number, number] | null;
  partial: boolean;
  quotaState: QuotaState;
  quotaObservedMs: number | null;
  /** 电池大图：Codex / Claude 是本周；Antigravity 是 Gemini 主模型那一组 */
  primary: LimitView | null;
  /** 其余窗口（5 小时、按模型周限），按显示顺序 */
  others: LimitView[];
  /** 胶囊点圆环可切换到的短窗口（5 小时）；没有就不切换 */
  short: LimitView | null;
  plan: string | null;
  credits: number | null;
  unlimitedCredits: boolean;
  balance: Balance | null;
  keySaved: boolean;
  keySource: "keyring" | "harness" | "env" | null;
  model: string | null;
  /** 累计会话数（本机日志 + App 账本） */
  sessions: number | null;
  /** null = 未找到 / 没有记录；0 = 有记录但没用 */
  d1: Tok | null;
  d30: Tok | null;
  d30Since: string | null;
  all: Tok | null;
  allSinceMs: number | null;
  cost1: number | null;
  cost30: number | null;
  /** 近 30 天里有缺价 token 的天数（含整天价格未知） */
  unpricedDays30: number;
  /** 近 30 天全部价格未知（有用量但一个价都没有） */
  costUnknown: boolean;
  costDays: { day: string; cost: number | null; unpriced: number; known: boolean }[];
  days: DayView[];
  coverageStart: string | null;
  today: string;
}

// 本机服务未同步时，所有窗口都保留同一次实测。不根据昨天的截止时间推断今天已补满。
const hasAgyQuota = (s: PlatformSnapshot) => s.platform === "agy" && s.quotaState !== "off"
  && s.quotaState !== "login" && !!s.quotaObservedMs && s.limits.length > 0;

function pickLimits(s: PlatformSnapshot, now: number) {
  const last = s.platform === "agy" && s.quotaState !== "ok";
  const limits = last && !hasAgyQuota(s) ? [] : s.limits;
  const ls = limits.map(l => ({
    ...limitView(last ? { ...l, resetsAtMs: null } : l, now),
    pace: s.quotaState === "ok" ? quotaPace(l, s.quotaObservedMs, now) : null,
  }));
  if (!ls.length) return { primary: null, others: [], short: null };
  // 其他模型池只出现在详情，不改变 Gemini 胶囊和菜单栏对应的窗口。
  const main = ls.filter(l => !l.id.startsWith("agy_pool_"));
  if (!main.length) return { primary: null, others: [], short: null };
  // 按模型的周限额（id 形如 seven_day_fable）不当大图；没有总的周额度时退回最长的窗口（例如只有 5 小时限制的档位）
  const primary = main.find(l => (l.windowMinutes ?? 0) >= 7 * 1440 && !l.id.startsWith("seven_day_"))
    ?? main.reduce((a, b) => ((b.windowMinutes ?? 0) > (a.windowMinutes ?? 0) ? b : a));
  const others = ls.filter(l => l !== primary);
  const short = main.find(l => l !== primary && (l.windowMinutes ?? 1e9) < 1440) ?? null;
  return { primary, others, short };
}

/** 首次读取的进度（0–99）：正在读、后台又给了已读 / 总量时才有。
 * 只有 Codex 首次读取（按文件数）和 Claude 全量补读（按 MB）给这个量；Antigravity、DeepSeek 读得快，没有，照旧只说"读取中" */
export const readPct = (v: Pick<PlatformView, "scanning" | "progress">): number | null => (v.scanning ? progressPct(v.progress) : null);

// 整天没有价格时，缺价量就是实际分项之和。不能让取整误差和另一平台的空闲日凑出免费用量。
const unpricedTokens = (d: DayView) => d.tok && d.cost == null ? tokTotal(d.tok) : d.unpriced || 0;

export function platformView(s: PlatformSnapshot, now: number): PlatformView {
  const off = s.status === "off";
  // 刚启动（starting）还没读完第一轮：算"读取中"，不算没找到（首次安装时账本还没有起点，之前会闪一下"未找到"）
  const found = s.status !== "missing" && !off;
  const days = s.days;
  const last = (n: number) => days.slice(Math.max(0, days.length - n));
  const sum = (ds: DayView[]) => {
    const known = ds.filter(d => d.tok);
    return known.length ? known.reduce((a, d) => addTok(a, d.tok!), zero()) : null;
  };
  const last30 = last(30);
  const firstKnown30 = last30.find(d => d.tok);
  const today = days[days.length - 1];
  // 合并后其他平台的零成本不应把仅有缺价用量的一天变成免费。
  const costDays = last30.map(d => {
    const tokens = d.tok && tokTotal(d.tok);
    const unpriced = unpricedTokens(d);
    const cost = tokens == null ? null : tokens === 0 ? 0
      : unpriced >= tokens && !d.cost ? null : d.cost;
    return { day: d.day, cost, unpriced, known: cost != null };
  });
  const knownCost = costDays.filter(d => d.known);
  const costUnknown = costDays.some(d => d.unpriced > 0)
    && !last30.some(d => d.cost != null && d.tok && (d.cost > 0 || tokTotal(d.tok) > d.unpriced));
  return {
    id: s.platform,
    balanceOnly: s.balanceOnly,
    off,
    found,
    scanning: s.status === "scanning" || s.status === "starting",
    progress: s.progress,
    partial: s.status === "partial",
    quotaState: hasAgyQuota(s) && s.quotaState === "loading" ? "waiting" : s.quotaState,
    quotaObservedMs: s.quotaObservedMs,
    ...pickLimits(s, now),
    plan: s.plan,
    credits: s.credits,
    unlimitedCredits: s.unlimitedCredits,
    balance: s.balance,
    keySaved: !!s.keySaved,
    keySource: s.keySource ?? (s.keySaved ? "keyring" : null),
    model: s.latestModel,
    sessions: s.cumulative?.threads || null,
    d1: today?.tok ?? null,
    d30: sum(last30),
    d30Since: firstKnown30 && firstKnown30 !== last30[0] ? firstKnown30.day : last30[0]?.day ?? null,
    all: s.cumulative?.tok ?? null,
    allSinceMs: s.cumulative?.sinceMs ?? null,
    cost1: costDays[costDays.length - 1]?.cost ?? null,
    cost30: !costUnknown && knownCost.length ? knownCost.reduce((a, d) => a + (d.cost ?? 0), 0) : null,
    unpricedDays30: costDays.filter(d => d.unpriced > 0).length,
    costUnknown,
    costDays,
    days,
    coverageStart: s.coverageStart,
    today: s.today,
  };
}

/** 总览：把各平台的逐日用量按日期加起来。某天只要有一个平台有记录就算有记录；成本只加已知的部分。 */
export function mergeSnapshots(snaps: Snapshots): PlatformSnapshot | null {
  const list = SOURCES.map(k => snaps[k]).filter((s): s is PlatformSnapshot => !!s && s.status !== "missing" && s.status !== "off");
  if (!list.length) return null;
  // 不用 Array.at：macOS 11 / 12 没升级过 Safari 的 WebKit 没有它（两个窗口都会报错、整块空白）
  const today = list.map(s => s.today).sort().pop()!;
  const byDay = new Map<string, DayView>();
  for (const s of list) {
    for (const d of s.days) {
      const cur = byDay.get(d.day) ?? { day: d.day, tok: null, cost: null, unpriced: 0 };
      if (d.tok) cur.tok = addTok(cur.tok ?? zero(), d.tok);
      if (d.cost != null) cur.cost = (cur.cost ?? 0) + d.cost;
      cur.unpriced += unpricedTokens(d);
      byDay.set(d.day, cur);
    }
  }
  const days = [...byDay.values()].filter(d => d.day <= today).sort((a, b) => (a.day < b.day ? -1 : 1));
  const cums = list.map(s => s.cumulative).filter((c): c is NonNullable<typeof c> => !!c);
  const starts = list.map(s => s.coverageStart).filter((x): x is string => !!x).sort();
  return {
    platform: list[0].platform, status: list.some(s => s.status === "scanning") ? "scanning" : list.some(s => s.status === "partial") ? "partial" : "ready", homeLabel: "", progress: null,
    scannedAtMs: Math.max(...list.map(s => s.scannedAtMs ?? 0)) || null, failedFiles: list.reduce((a, s) => a + s.failedFiles, 0),
    quotaState: "ok", quotaObservedMs: null, limits: [], plan: null, credits: null, unlimitedCredits: false, balance: null,
    latestModel: null, coverageStart: starts[0] ?? null, today, days,
    cumulative: cums.length ? { tok: cums.reduce((a, c) => addTok(a, c.tok), zero()), sinceMs: Math.min(...cums.map(c => c.sinceMs)), threads: cums.reduce((a, c) => a + c.threads, 0) } : null,
    priceCheckedAt: "",
  };
}

export function overviewView(snaps: Snapshots, now: number): PlatformView | null {
  const m = mergeSnapshots(snaps);
  return m ? { ...platformView(m, now), id: "overview" } : null;
}

/** 额度状态词：剩余 0 是"用完"，其余按电量分级 */
export const levelWord = (remaining: number) => (remaining <= 0 ? "用完" : QUOTA_LEVEL_LABEL[quotaLevel(remaining)]);

/** DeepSeek 余额低于这个数算偏低（按币种）；没列的币种按 1 */
export const BALANCE_LOW: Record<string, number> = { CNY: 5, USD: 1 };
/** DeepSeek 余额分级：0 用完（红）、偏低（黄）；够用不标 */
export function balanceLevel(b: Balance | null): { level: QuotaLevel; word: string } | null {
  if (!b) return null;
  if (b.amount <= 0) return { level: "critical", word: "用完" };
  if (b.amount < (BALANCE_LOW[b.currency] ?? 1)) return { level: "low", word: "偏低" };
  return null;
}

/** 先筛选，再算总览、提示和各页。原始快照保留，恢复显示不用等下一轮读取。 */
export function visibleSnapshots(raw: Snapshots, hidden: SourceId[], consent?: Consent | null): Snapshots {
  return mapSources(id => {
    const s = raw[id];
    if (!s || hidden.includes(id) || consent === null) return null;
    if (id === "ds" && (consent ? !consent.ds && consent.dsBalance : s.status === "off" && s.quotaState !== "off")) {
      return { ...s, status: "missing", balanceOnly: true, latestModel: null, coverageStart: null, days: [], cumulative: null, progress: null };
    }
    if (consent && !consent[id]) return null;
    if (s.status === "off") return null;
    if (s.status === "missing" && !(id === "ds" && (s.keySaved || s.balance))
      && !(hasAgyQuota(s) && (!consent || consent.agyQuota))) return null;
    const quota = PLATFORMS[id].quota;
    if (consent && quota && !consent[quota]) {
      return { ...s, limits: [], plan: null, balance: null, keySource: null, keySaved: false, quotaState: "off", quotaObservedMs: null };
    }
    return s;
  });
}

/** 还没有快照和没有可见平台都不能回退到全部平台。 */
export const isConnected = (v: PlatformView | null) =>
  !!v && !v.off && (v.found || ((v.id === "zcode" || v.id === "minimax") && !!v.plan) || (v.id === "agy" && !!v.primary) || (v.id === "ds" && (v.balanceOnly || v.keySaved || !!v.balance)));

export function connectedSources(views: Record<SourceId, PlatformView | null>): SourceId[] {
  return SOURCES.filter(id => isConnected(views[id]));
}

/** 一眼看的额度（胶囊和总览卡片共用，两处显示同一个数）：本周和 5 小时里剩得少的那个，一样少时用本周。
 *  按模型的周额度（例如只限某个模型的周上限）不算：只在平台页的细条和卡片的悬停提示里看 */
export function headline(v: PlatformView): LimitView | null {
  if (!v.primary) return null;
  return v.short && v.short.remaining < v.primary.remaining ? v.short : v.primary;
}

/** 额度窗口的短名：5 小时 → 5h，"Fable 本周" → Fable，本周 → 周 */
export const limitTag = (l: LimitView) =>
  l.id.startsWith("seven_day_") ? l.label.replace(/\s*本周$/, "") : (l.windowMinutes ?? 1e9) < 1440 ? `${Math.round((l.windowMinutes ?? 300) / 60)}h` : (l.windowMinutes ?? 0) >= 7 * 1440 ? "周" : l.label;

/** 平台额度是不是"旧的"：记录过旧（待刷新）或这次没取到（暂时取不到）时照旧显示上次的数，但要标出来 */
export const quotaStale = (v: PlatformView) => !!v.primary && v.quotaState !== "ok" && v.quotaState !== "loading";

/** 胶囊、总览和详情共用上次成功时间，和本轮扫描时间分开。 */
export function agyLastReading(v: PlatformView) {
  if (v.id !== "agy" || !quotaStale(v) || !v.quotaObservedMs) return null;
  const date = new Date(v.quotaObservedMs);
  const time = `上次读取 ${date.getFullYear()}/${fMD(date)} ${fTime(date)}`;
  const reason = QUOTA_STATE_TIP.agy?.[v.quotaState]?.split("\n")[0];
  return { label: "未同步", time, tip: [time, reason].filter(Boolean).join("\n") };
}
