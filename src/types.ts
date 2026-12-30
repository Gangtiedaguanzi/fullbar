import type platforms from "./platforms.json";
import type v010Consent from "./consent-v010.json";

/** inp = 未缓存输入，cw = 缓存写入，cr = 缓存读取，out = 输出（含推理），rsn = 其中推理 */
export interface Tok {
  inp: number;
  cw: number;
  cr: number;
  /** 1 缓存读取不全，2 写入不全，3 两者都不全 */
  cacheMissing?: number;
  out: number;
  rsn: number;
}

export interface RateWindow {
  usedPercent: number;
  windowMinutes: number | null;
  resetsAtMs: number | null;
}

export interface QuotaSnapshot {
  observedMs: number;
  primary: RateWindow | null;
  secondary: RateWindow | null;
  planType: string | null;
  creditsBalance: number | null;
  hasCredits: boolean | null;
  unlimitedCredits: boolean | null;
}

export interface DayView {
  day: string;
  /** null = 早于账本起点（无记录）；有值 = 有记录（可能是 0） */
  tok: Tok | null;
  /** null 且 tok 有值 = 价格未知（不当 0） */
  cost: number | null;
  /** 价格表外的 token 数 */
  unpriced: number;
}

export interface CodexSnapshot {
  status: "starting" | "scanning" | "ready" | "missing";
  homeLabel: string;
  progress: [number, number] | null;
  scannedAtMs: number | null;
  failedFiles: number;
  quota: QuotaSnapshot | null;
  latestModel: string | null;
  coverageStart: string | null;
  today: string;
  days: DayView[];
  cumulative: { tok: Tok; sinceMs: number; threads: number } | null;
  priceCheckedAt: string;
}

export type SourceId = keyof typeof platforms;
export type PlatformId = "overview" | SourceId;

/**
 * 额度来源的状态（界面只显示状态词，解释在悬停提示里）。
 * waiting 表示等待下次额度查询，例如本机套餐变化后不能沿用旧额度。
 * ok 有数据；loading 正在取；login 未登录（找不到凭据）；expired 登录过期 / 401；
 * not-running 本机服务没开（Antigravity）；no-key 没设 API key（DeepSeek）；
 * unsupported 这一版取不到（Antigravity 不在命令行里给令牌）；error 暂时取不到；off 用户没授权（欢迎页 / 设置里关着）
 */
export type QuotaState = "ok" | "loading" | "waiting" | "login" | "expired" | "not-running" | "no-key" | "unsupported" | "error" | "off";

/** 一个额度窗口：Codex / Claude 的周、5 小时、按模型周限；Antigravity 的一组模型 */
export interface Limit {
  id: string;
  label: string;
  usedPercent: number;
  windowMinutes: number | null;
  resetsAtMs: number | null;
}

/** DeepSeek 余额（官方接口返回的币种） */
export interface Balance {
  amount: number;
  currency: string;
  granted: number | null;
  toppedUp: number | null;
}

/** 各平台统一的快照（Codex 由 CodexSnapshot 转换） */
export interface PlatformSnapshot {
  platform: SourceId;
  /** 前端派生。明确只授权 DeepSeek 余额，不展示本地会话。 */
  balanceOnly?: boolean;
  /** off：用户没授权读这个平台的本机记录 */
  status: "starting" | "scanning" | "ready" | "partial" | "missing" | "off";
  homeLabel: string;
  progress: [number, number] | null;
  scannedAtMs: number | null;
  failedFiles: number;
  quotaState: QuotaState;
  quotaObservedMs: number | null;
  limits: Limit[];
  plan: string | null;
  credits: number | null;
  unlimitedCredits: boolean;
  balance: Balance | null;
  /** DeepSeek：key 已存进系统凭据管理器（界面只显示"已保存"，不回显） */
  keySaved?: boolean;
  /** key 从哪来：keyring（面板里粘贴、存在系统凭据管理器）| harness（DeepSeek Harness 保存的）| env（环境变量 DEEPSEEK_API_KEY） */
  keySource?: "keyring" | "harness" | "env" | null;
  latestModel: string | null;
  coverageStart: string | null;
  today: string;
  days: DayView[];
  cumulative: { tok: Tok; sinceMs: number; threads: number } | null;
  priceCheckedAt: string;
}

export type Snapshots = Record<SourceId, PlatformSnapshot | null>;

export type Material = "acrylic" | "mica" | "vibrancy" | "none" | "browser";

export interface Desktop {
  capsuleVisible: boolean;
  menuPercent: boolean;
  panelPinned: boolean;
  idleMinutes: 0 | 1 | 5;
}

export interface UiState {
  desktop: Desktop;
  panelGeneration: number;
  idleRevision: number;
  saveFailed?: boolean;
  hiddenPlatforms: SourceId[];
  material: Material;
  pinned: boolean;
  folded: boolean;
  panelVisible: boolean;
  /** 面板在胶囊上方（屏幕下沿放不下）：展开动画从下往上 */
  panelAbove: boolean;
  /** Claude 令牌过期时在后台让 Claude Code 自己续期（设置开关） */
  claudeRenew: boolean;
  /** 已经在欢迎页点过"开始使用"（没点过：面板显示欢迎页） */
  consented: boolean;
  /** 外观：system（跟随系统）| dark | light */
  appearance?: "system" | "dark" | "light";
}

/** 授权：每个平台读什么、连什么（欢迎页一次同意，设置里随时改） */
export type Consent = Record<SourceId | keyof typeof v010Consent, boolean>;

/** 本机装了哪些工具（只看目录和程序在不在） */
export interface Tools extends Record<SourceId, boolean> {
  claudeCli: boolean;
  /** 找到了 Claude Code 的登录（Mac 只看钥匙串条目在不在）；null：后台没查 */
  claudeLogin: boolean | null;
  dsHarnessKey: boolean;
}

export type ConnectState = "idle" | "waiting" | "done" | "failed" | "no-cli";

export interface Setup {
  pendingPlatforms: SourceId[];
  /** null：显示欢迎页 */
  consent: Consent | null;
  defaults: Consent;
  tools: Tools;
  autostart: boolean;
  claudeRenew: boolean;
  connect: ConnectState;
  version: string;
  update: { state: "idle" | "checking" | "latest" | "unreachable" | "available" | "downloading" | "failed" | "move"; version: string | null };
}

/** 任务（会话）里一个模型的用量 */
export interface TaskModel {
  model: string;
  tok: Tok;
  /** 有价格部分的估算成本（美元） */
  cost: number;
  /** 价格表外的 token 数（这部分成本未知，不当 0） */
  unpriced: number;
}

/** 一个任务（Codex 线程、Claude 会话、Antigravity 对话、DeepSeek 会话）。只有元数据，没有标题和正文。 */
export interface TaskRow {
  platform: SourceId;
  id: string;
  /** 项目文件夹名（工作目录最后一段）；平台不记工作目录时为空 */
  project: string;
  firstMs: number;
  lastMs: number;
  models: TaskModel[];
}

export interface TasksData {
  tasks: TaskRow[];
  /** 各平台任务明细从哪天起（本地 "YYYY-MM-DD"）；更早只有逐日总数 */
  since: Partial<Record<SourceId, string>>;
}
