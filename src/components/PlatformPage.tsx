import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { LimitView, PlatformView } from "../lib/view";
import { BALANCE_LOW, balanceLevel, CODEX_REFRESH_HOW, levelWord, PLATFORM_NAME, QUOTA_STATE_LABEL, QUOTA_STATE_TIP, quotaLevel, readPct, stateLabel, tokTotal } from "../lib/view";
import { clearDeepseekKey, refresh, saveDeepseekKey } from "../lib/bridge";
import { reducedMotion, useSetup, useSpring } from "../lib/hooks";
import { fAgo, fDate, fDur, fMD, fMoney, fPlan, fProgress, fTime, fTok, fUsd, moneyParts, parseDay, tokStr } from "../lib/format";
import type { SourceId, Tok } from "../types";
import { CostChart } from "./CostChart";
import { Heatmap, type HeatMode } from "./Heatmap";
import { useIndicator } from "./Motion";
import { ClaudeConnect } from "./Setup";

// 界面只放标题、数字和必要状态词；口径、来源、时间等解释都放悬停提示（data-tip）。

export const TokNum = ({ t }: { t: Tok | null }) => {
  const f = fTok(t ? tokTotal(t) : null);
  return <>{f.n}{f.u && <small>{f.u}</small>}</>;
};

const breakdown = (t: Tok | null, since?: string) =>
  t ? `${since ? since + "\n" : ""}合计 ${tokStr(tokTotal(t))} token\n缓存读取 ${tokStr(t.cr)}\n未缓存输入 ${tokStr(t.inp + t.cw)}\n输出（含推理）${tokStr(t.out)}` : undefined;

const fill = (rem: number) => (rem > 0 ? Math.max(rem, 3) : 0);

/**
 * 电量式额度条：外框 + 正极头，按剩余量变绿 / 黄 / 红。
 * 填充整条铺满、用 translateX 推出来（不改宽度，不重排）；数变了才动（换页时直接是新值）。
 */
export function Battery({ w }: { w: { remaining: number } | null }) {
  const rem = w?.remaining ?? 0;
  const level = w ? quotaLevel(rem) : "none";
  const p = w ? fill(rem) : 0;
  return (
    <div className="battery" data-level={level} role="meter" aria-valuenow={rem} aria-valuemin={0} aria-valuemax={100} aria-label={w ? `剩余 ${rem}%，${levelWord(rem)}` : "暂无额度"}>
      <div className="cell"><div className="track"><i style={{ "--p": p } as CSSProperties} /></div></div>
      <span className="nub" />
    </div>
  );
}

export const when = (ms: number) => `${fDate(new Date(ms))} ${fTime(new Date(ms))}`;

/** 线性图标（24px，放在 52px 圆底盘里）：放大镜 = 没找到；时钟 = 等待中；钥匙 = 要登录 / 要 key */
export const EmptyIcon = ({ kind }: { kind: "search" | "wait" | "key" }) => (
  <span className="empty-ic" aria-hidden="true">
    <svg viewBox="0 0 24 24">
      <g fill="none" stroke="currentColor" strokeWidth="1.75" strokeLinecap="round" strokeLinejoin="round">
        {kind === "search" ? (
          <><circle cx="10.5" cy="10.5" r="6.25" /><path d="M15.2 15.2 20 20" /></>
        ) : kind === "wait" ? (
          <><circle cx="12" cy="12" r="8" /><path d="M12 7.5v4.75l3 2" /></>
        ) : (
          <><circle cx="8" cy="15" r="4" /><path d="M10.9 12.1 19 4M16 7l2.5 2.5M14 9l2 2" /></>
        )}
      </g>
    </svg>
  </span>
);

const NOT_FOUND_TIP: Record<SourceId, string> = {
  codex: "~/.codex/sessions 里还没有会话日志",
  claude: "~/.claude/projects 里还没有会话日志",
  agy: "~/.gemini/antigravity 里还没有会话记录",
  ds: "~/.dsh/sessions 里还没有 DeepSeek Harness 会话",
};

const QUOTA_SOURCE_TIP: Record<SourceId, string> = {
  codex: "这台电脑上的 Codex 每次回复时更新\n云端任务、网页、手机和别的电脑上用的这里看不到",
  claude: "Anthropic 官方接口，打开面板时更新，最多每 10 分钟一次",
  agy: "Antigravity 本机服务（只连本机），打开面板时更新",
  ds: "DeepSeek 官方接口，打开面板时更新，最多每 30 分钟一次\nkey 存在系统凭据管理器里（或环境变量 DEEPSEEK_API_KEY）",
};

/** 本机没有这个平台的数据：整页只放一张居中的引导 */
function NotFound({ id, compact }: { id: SourceId; compact?: boolean }) {
  return (
    <section className={`empty-state${compact ? " compact" : ""}`} data-tip={NOT_FOUND_TIP[id]}>
      <EmptyIcon kind="search" />
      <h4>没有找到 {PLATFORM_NAME[id]} 数据</h4>
      <button className="pill-btn" onClick={() => void refresh(id)}>重新扫描</button>
    </section>
  );
}

const sid = (v: PlatformView) => v.id as SourceId;
const leftText = (l: LimitView) => (l.inferred ? "已重置" : l.leftMs != null ? fDur(l.leftMs) : "");
const resetTip = (l: LimitView) => (l.inferred ? "已过重置时间，按已重置算" : l.resetsAtMs ? `${when(l.resetsAtMs)} 重置` : undefined);

/** 其余额度窗口（5 小时、按模型周限）：一行一个细条，标签列按最长的对齐 */
function LimitRows({ rows }: { rows: LimitView[] }) {
  if (!rows.length) return null;
  return (
    <div className="lims">
      {rows.map(l => (
        <div key={l.id} className="lim" data-level={quotaLevel(l.remaining)}>
          <span className="ln" data-tip={resetTip(l)}>{l.label}</span>
          <span className="bar"><i style={{ "--p": fill(l.remaining) } as CSSProperties} /></span>
          <span className="lv num">{l.remaining}%</span>
          <span className="lt num" data-tip={resetTip(l)}>{leftText(l)}</span>
        </div>
      ))}
    </div>
  );
}

/** 主额度：最长的窗口当大数字 + 电池；其余窗口一行一个细条。取不到额度时大数字位置放状态词，电池留空槽，版面不跳。 */
function QuotaHero({ v }: { v: PlatformView }) {
  const p = v.primary;
  const id = sid(v);
  const n = useSpring(p?.remaining ?? 0);
  if (!p) {
    const state = v.quotaState;
    // Codex 的 loading 只表示日志里没有额度记录（企业版没有额度窗口，或还没用过），读完了就不是"正在读取"
    const reading = v.scanning || (state === "loading" && id !== "codex");
    // 首次读取有进度时（Codex 按文件数、Claude 补读按 MB）带上百分比，和胶囊、总览卡一致
    const word = state === "ok" || state === "loading" ? (reading ? (v.scanning ? fProgress(v.progress) : "正在读取") : "暂无额度") : stateLabel(id, state);
    const none = !reading && id === "codex" ? "本机日志里还没有额度记录\n用一次 Codex 后出现；部分账户类型没有额度限制" : null;
    const tip = [QUOTA_STATE_TIP[id]?.[state], none, readPct(v) != null ? "正在读取本机日志，读完自动显示" : null, QUOTA_SOURCE_TIP[id]].filter(Boolean).join("\n");
    return (
      <>
        <div className="q-row"><span className="label">额度</span></div>
        <div className="big"><span className="n st" data-tip={tip}>{word}</span>{id === "claude" && state === "login" && <ConnectSlot />}</div>
        <Battery w={null} />
      </>
    );
  }
  const level = quotaLevel(p.remaining);
  // 读取中（启动后还没取到新的）不算旧
  const stale = v.quotaState !== "ok" && v.quotaState !== "loading";
  // Claude 令牌过期 / Codex 额度记录太旧：照旧显示上次的额度，状态词"待刷新"，悬停说多久前更新的
  const staleTip = (id === "claude" || id === "codex") && v.quotaState === "expired" && v.quotaObservedMs
    ? `${fAgo(Date.now() - v.quotaObservedMs)}更新 · ${id === "claude" ? "用一次 Claude Code 就会刷新" : CODEX_REFRESH_HOW}`
    : stale ? QUOTA_STATE_TIP[id]?.[v.quotaState] : undefined;
  const tip = [
    v.quotaObservedMs ? `额度记录于 ${when(v.quotaObservedMs)}` : null,
    p.inferred && p.resetsAtMs ? `记下的重置时间 ${when(p.resetsAtMs)} 已过，按已重置算` : null,
    staleTip,
    QUOTA_SOURCE_TIP[id],
  ].filter(Boolean).join("\n");
  return (
    <>
      <div className="q-row">
        <span className="label" data-tip={tip}>{p.label}剩余</span>
        <span className="left num" data-tip={resetTip(p)}><b>{leftText(p)}</b></span>
      </div>
      <div className="big" data-level={level}>
        {/* 额度记录过旧 / 这次没取到：数字变淡（和胶囊、总览卡一致）；告急时数字变红 */}
        <span className={`n num${stale ? " dim" : ""}`} data-tip={`已用 ${p.used}%`}>{Math.round(n)}<small>%</small></span>
        {stale ? <span className="lvl state" data-tip={staleTip}>{stateLabel(id, v.quotaState)}</span> : <span className="lvl">{levelWord(p.remaining)}</span>}
      </div>
      <Battery w={p} />
      <LimitRows rows={v.others} />
    </>
  );
}

/** Claude 没登录：大数字旁边放"连接"（后台运行 claude auth login） */
function ConnectSlot() {
  const setup = useSetup();
  return setup ? <span className="lvl state"><ClaudeConnect setup={setup} force /></span> : null;
}

/** Codex 第一次读取本机日志、还没读完（只有首次读取时快照带进度） */
const isFirstRead = (v: PlatformView) => v.id === "codex" && v.scanning && !!v.progress;

export function Stats({ v, tips }: { v: PlatformView; tips?: { d1?: string; d30?: string; all?: string } }) {
  // 读取进度（Codex 首次读取、Claude 全量补读）：放在"累计"格，读完换回数字。Claude 从新到旧读，今天、近 30 天先出数，累计最后才全
  const pct = readPct(v);
  const progress = pct == null ? null : (
    <div className="stat" data-tip={`正在读取本机日志，已读 ${pct}%\n读完自动显示累计`}><span className="k">累计</span><span className="v">读取中 <span className="num">{pct}%</span></span></div>
  );
  // Codex 第一次读取时从旧到新读（去重依赖这个顺序），读完之前"今天"等数字不全：先显示"读取中"
  if (isFirstRead(v)) {
    const tip = "第一次读取本机日志，读完自动显示";
    return (
      <div className="stats" data-block="stats">
        {["今天", "近 30 天"].map(k => <div key={k} className="stat" data-tip={tip}><span className="k">{k}</span><span className="v">读取中</span></div>)}
        {progress ?? <div className="stat" data-tip={tip}><span className="k">累计</span><span className="v">读取中</span></div>}
      </div>
    );
  }
  return (
    <div className="stats" data-block="stats">
      <div className="stat" data-tip={tips?.d1 ?? breakdown(v.d1, "从今天 00:00 起")}><span className="k">今天</span><span className="v num"><TokNum t={v.d1} /></span></div>
      <div className="stat" data-tip={tips?.d30 ?? breakdown(v.d30, v.d30Since ? `从 ${fMD(parseDay(v.d30Since))} 起` : undefined)}><span className="k">近 30 天</span><span className="v num"><TokNum t={v.d30} /></span></div>
      {progress ?? <div className="stat" data-tip={tips?.all ?? breakdown(v.all, v.allSinceMs ? `从 ${fMD(new Date(v.allSinceMs))} 起（本机日志加 App 账本）` : undefined)}><span className="k">累计</span><span className="v num"><TokNum t={v.all} /></span></div>}
    </div>
  );
}

/** 账户卡：整页唯一的卡片。上面是套餐，下面几行账户信息 */
/** 文字被省略号截断时，悬停提示里补上全文（没截断就只用原来的提示） */
export function useClipTip<T extends HTMLElement>(text: ReactNode, tip?: string) {
  const ref = useRef<T>(null);
  const [clipped, setClipped] = useState(false);
  useLayoutEffect(() => {
    const e = ref.current;
    if (e) setClipped(e.scrollWidth > e.clientWidth + 1);
  });
  return [ref, clipped && typeof text === "string" ? [text, tip].filter(Boolean).join("\n") : tip] as const;
}

function AcctRow({ k, val, tip }: { k: string; val: ReactNode; tip?: string }) {
  const [ref, t] = useClipTip<HTMLElement>(val, tip);
  return <div className="row"><dt>{k}</dt><dd ref={ref} className="num" data-tip={t}>{val}</dd></div>;
}

function AccountCard({ plan, rows, planTip }: { plan: string; rows: [string, ReactNode, string?][]; planTip?: string }) {
  const [ref, tip] = useClipTip<HTMLDivElement>(plan, planTip);
  return (
    <aside className="acct" data-block="acct">
      <span className="label">账户</span>
      <div ref={ref} className="plan" data-tip={tip}>{plan}</div>
      {rows.length > 0 && (
        <dl>
          {rows.map(([k, val, t]) => <AcctRow key={k} k={k} val={val} tip={t} />)}
        </dl>
      )}
    </aside>
  );
}

/** 账户卡里的"任务 N ›"：点一下去任务页，只看这个平台 */
interface TaskLink { count: number | null; open?: () => void; reading?: boolean }
function accountRows(v: PlatformView, tl?: TaskLink): [string, ReactNode, string?][] {
  const rows: [string, ReactNode, string?][] = [];
  if (v.id === "codex" && (v.unlimitedCredits || v.credits != null)) {
    rows.push(["积分", v.unlimitedCredits ? "不限" : v.credits!.toLocaleString("en-US", { minimumFractionDigits: 2, maximumFractionDigits: 2 }), "Codex 积分余额"]);
  }
  if (v.model) rows.push(["模型", v.model, "最近一次会话用的模型"]);
  const tr = taskRow(tl);
  if (tr) rows.push(tr);
  else if (v.sessions) rows.push(["会话", v.sessions.toLocaleString("en-US"), "累计会话数（本机日志加 App 账本）"]);
  return rows;
}

function taskRow(tl?: TaskLink): [string, ReactNode, string?] | null {
  if (!tl?.open || tl.count == null) return null;
  // 首次补读任务明细时还没有任务：显示"读取中"，不显示 0
  if (tl.reading) return ["任务", "读取中", "正在读取任务明细，读完自动显示"];
  return ["任务", <button className="link-btn" onClick={tl.open}>{tl.count.toLocaleString("en-US")} ›</button>, "看每个任务的 token 和成本"];
}

export function CostRow({ v, unknownTip }: { v: PlatformView; unknownTip?: string }) {
  const f = v.costDays.some(d => d.cost != null) && !v.costUnknown;
  const unknown = v.costUnknown;
  const tip = [
    "按公开 API 价格折算，缓存读取按缓存价，不是账单",
    unknown ? unknownTip ?? "这些模型还没有公开价格，成本记为未知，不当 0" : null,
    f && v.unpricedDays30 > 0 ? `带圆点的 ${v.unpricedDays30} 天有价格表外的模型，那部分记为未知，不当 0` : null,
  ].filter(Boolean).join("\n");
  // Codex 第一次读取（从旧到新）读完之前成本不全：先显示"读取中"
  const first = isFirstRead(v);
  const val = (x: number | null) => (first ? "读取中" : unknown ? "未知" : f ? fUsd(x) : "—");
  return (
    <section className="cost">
      <div className="side">
        <span className="label" data-tip={tip}>成本估算</span>
        <span className="v lg num">{val(v.cost30)}</span>
        <span className="k">近 30 天</span>
      </div>
      {f && !first ? <CostChart items={v.costDays} /> : <span />}
      <div className="side r"><span className="k">今天</span><span className="v num">{val(v.cost1)}</span></div>
    </section>
  );
}

const MODES = [["day", "每天"], ["week", "每周"], ["cum", "累计"]] as const;
const ACT_TIP = "每格一天，颜色越亮 token 越多\n暗格：有记录但当天没用\n几乎看不见的格子：还没有记录";

/** 活动：每天 / 每周 / 累计。三种视图是同一张图换颜色（见 Heatmap） */
export function ActivityRow({ v }: { v: PlatformView }) {
  const [mode, setMode] = useState<HeatMode>("day");
  const seg = useRef<HTMLDivElement>(null);
  useIndicator(seg, mode);
  return (
    // data-swap=blend：活动日历在各页几何完全一样（同一套格子），换页时新图在旧图上淡入，只是颜色渐变
    <section className="act" data-swap="blend">
      <div className="act-h">
        <span className="label" data-tip={ACT_TIP}>活动</span>
        <div className="seg" ref={seg}>
          <span className="ind" />
          {MODES.map(([m, l]) => <button key={m} aria-pressed={mode === m} onClick={() => setMode(m)}>{l}</button>)}
        </div>
      </div>
      <Heatmap days={v.days} mode={mode} found={v.found} name={PLATFORM_NAME[v.id]} />
    </section>
  );
}

/** 平台页下半部分：成本 + 活动（总览也用） */
export const Lower = ({ v }: { v: PlatformView }) => (
  <>
    <div className="rule c" />
    <CostRow v={v} />
    <div className="rule c" />
    <ActivityRow v={v} />
  </>
);

/** DeepSeek：按量付费，没有额度，大数字是余额；API key 在这里粘贴，账户卡里能更换 */
function DeepSeekPage({ v, tl }: { v: PlatformView; tl?: TaskLink }) {
  const [editing, setEditing] = useState(false);
  const [key, setKey] = useState("");
  // 保存后先按"已保存"显示，后台确认（快照里的 keySaved）以后以后台为准
  const [override, setOverride] = useState<boolean | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  useEffect(() => setOverride(null), [v.keySaved]);
  const saved = override ?? v.keySaved;
  const b = v.balance;
  const noKey = !saved;
  const tip = [
    v.quotaObservedMs ? `记录于 ${when(v.quotaObservedMs)}` : null,
    noKey ? QUOTA_STATE_TIP.ds?.["no-key"] : v.quotaState !== "ok" ? QUOTA_STATE_TIP.ds?.[v.quotaState] : null,
    QUOTA_SOURCE_TIP.ds,
  ].filter(Boolean).join("\n");
  const submit = async () => {
    const k = key.trim();
    if (!k) return;
    try {
      await saveDeepseekKey(k);
      setFailed(null);
      setOverride(true);
      setEditing(false);
    } catch (e) {
      setFailed(typeof e === "string" ? e : "没能保存");
    }
    setKey("");
  };
  const remove = async () => {
    await clearDeepseekKey();
    setOverride(false);
    setEditing(false);
  };
  const amount = b ? moneyParts(b.amount, b.currency) : null;
  const bl = balanceLevel(b);
  const state = failed ? <span className="lvl state" data-tip={failed}>没存上</span>
    : noKey ? <span className="lvl state">{QUOTA_STATE_LABEL["no-key"]}</span>
    : v.quotaState !== "ok" ? <span className="lvl state">{stateLabel("ds", v.quotaState)}</span>
    : bl ? <span className="lvl" data-tip={bl.level === "low" ? `低于 ${fMoney(BALANCE_LOW[b!.currency] ?? 1, b!.currency)}` : undefined}>{bl.word}</span> : null;
  const keyRow: [string, ReactNode, string?] = ["API key",
    <button className="link-btn" onClick={() => setEditing(e => !e)}>{noKey ? "未设置" : v.keySource === "env" ? "环境变量" : v.keySource === "harness" ? "Harness" : "已保存"}</button>,
    noKey ? "点一下粘贴 key" : v.keySource === "env" ? "用的是环境变量 DEEPSEEK_API_KEY\n点一下粘贴一个 key，会优先使用它" : v.keySource === "harness" ? "用的是 DeepSeek Harness 保存的 key\n点一下粘贴一个 key，会优先使用它" : "存在系统凭据管理器里\n点一下更换"];
  const rows: [string, ReactNode, string?][] = [keyRow];
  // 充值 / 赠送：放在余额下面，细条是各占余额的比例
  const parts = b ? ([["充值", b.toppedUp, "充值余额"], ["赠送", b.granted, "赠送余额"]] as const).filter(([, x]) => x != null) as [string, number, string][] : [];
  const partSum = parts.reduce((a, [, x]) => a + Math.max(x, 0), 0);
  // 没有 Harness 会话记录（只填了 key）时没有任务，不摆"任务 0"
  const tr = v.found ? taskRow(tl) : null;
  if (tr) rows.push(tr);
  return (
    <>
      <div className="top" data-n="ds">
        <div className="qcol" data-block="quota">
          <div className="q-row"><span className="label" data-tip={tip}>余额</span></div>
          <div className="big" data-level={bl?.level ?? "none"}>
            <span className="n num">{amount ? <><small className="cur">{amount.sym}</small>{amount.n}</> : "—"}</span>
            {state}
          </div>
          {parts.length > 0 && (
            <div className="lims bal">
              {parts.map(([k, x, t]) => (
                <div key={k} className="lim">
                  <span className="ln" data-tip={t}>{k}</span>
                  <span className="bar"><i style={{ "--p": partSum > 0 ? fill(Math.round(Math.max(x, 0) / partSum * 100)) : 0 } as CSSProperties} /></span>
                  <span className="lv num" data-tip={t}>{fMoney(x, b!.currency)}</span>
                </div>
              ))}
            </div>
          )}
          {(editing || noKey) && (
            <form className="key-form" onSubmit={e => { e.preventDefault(); void submit(); }}>
              <input type="password" autoComplete="off" spellCheck={false} placeholder="粘贴 API key" value={key} onChange={e => setKey(e.target.value)} aria-label="DeepSeek API key" />
              <button className="pill-btn" type="submit" disabled={!key.trim()}>保存</button>
              {saved && v.keySource === "keyring" && <button className="pill-btn quiet" type="button" onClick={() => void remove()} data-tip="从系统凭据管理器里删掉">移除</button>}
              {saved && <button className="pill-btn quiet" type="button" onClick={() => setEditing(false)}>取消</button>}
            </form>
          )}
        </div>
        <AccountCard plan="按量付费" rows={rows} />
        {/* 没有 Harness 的会话记录时今天 / 近 30 天 / 累计都是"—"，不摆 */}
        {v.found && <><div className="rule" /><Stats v={v} /></>}
      </div>
      {v.found ? <Lower v={v} /> : saved ? (
        // 只填了 API key、没装 DeepSeek Harness：只有余额，用量要 Harness 的会话记录（重新扫描没用，不放按钮）
        <section className="empty-state compact" data-tip={"用量来自 DeepSeek Harness 的会话记录（~/.dsh/sessions）\n只填 API key 时只显示余额"}>
          <EmptyIcon kind="search" />
          <h4>没有用量记录</h4>
        </section>
      ) : <NotFound id="ds" compact />}
    </>
  );
}

/** 额度区按条数换尺寸（styles.css 的 .top[data-n]）：1 条 = 大数字 + 大电池，2 条中号，3 条照旧，4 条以上收紧 */
const quotaCount = (v: PlatformView) => (v.primary ? Math.min(1 + v.others.length, 4) : 1);

export function PlatformPage({ v, taskCount, onTasks }: { v: PlatformView; taskCount?: number | null; onTasks?: () => void }): ReactNode {
  const id = sid(v);
  const tl: TaskLink = { count: taskCount ?? null, open: onTasks, reading: taskCount === 0 && v.scanning };
  const rows = accountRows(v, tl);
  if (id === "ds") return <DeepSeekPage v={v} tl={tl} />;
  if (!v.found) return <NotFound id={id} />;
  return (
    <>
      <div className="top" data-n={quotaCount(v)}>
        <div className="qcol" data-block="quota">
          <QuotaHero v={v} />
        </div>
        <AccountCard plan={v.plan ? fPlan(v.plan) : "—"} rows={rows} />
        <div className="rule" />
        <Stats v={v} />
      </div>
      <Lower v={v} />
    </>
  );
}
