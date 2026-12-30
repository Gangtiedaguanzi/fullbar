import { demoParams } from "../lib/params";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import type { SourceId, TaskRow, TasksData, Tok } from "../types";
import { tokTotal } from "../lib/view";
import { PLATFORM_NAME, SOURCES } from "../lib/platforms";
import { fMD, fTime, fUsd, parseDay } from "../lib/format";
import { useIndicator } from "./Motion";
import { PlatformIcon } from "./PlatformIcon";
import { breakdown as tokTip, EmptyIcon, TokNum, useClipTip } from "./PlatformPage";

// 任务页：按任务（Codex 线程、Claude 会话、Antigravity 对话、DeepSeek 会话）× 模型看 token 和估算成本。
// 任务名只用元数据：项目文件夹名 + 开始时间 + 会话 id 短码；不读标题和正文。
// 只有硬盘上还在的会话和以后的会话有明细，更早的只有逐日总数，界面上不补、不估。

export type TaskFilter = SourceId | "all";
type Sort = "recent" | "cost";

const PAGE = 40;

interface Sum { tok: Tok; cost: number; unpriced: number }
const ZERO: Tok = { inp: 0, cw: 0, cr: 0, out: 0, rsn: 0 };
const addTok = (a: Tok, b: Tok): Tok => ({ inp: a.inp + b.inp, cw: a.cw + b.cw, cr: a.cr + b.cr, out: a.out + b.out, rsn: a.rsn + b.rsn, cacheMissing: (a.cacheMissing ?? 0) | (b.inp + b.cr + b.cw ? b.cacheMissing ?? 0 : 0) });

function sumOf(t: TaskRow): Sum {
  return t.models.reduce<Sum>((s, m) => ({ tok: addTok(s.tok, m.tok), cost: s.cost + m.cost, unpriced: s.unpriced + m.unpriced }), { tok: ZERO, cost: 0, unpriced: 0 });
}

/** 成本：全部没价格 = 未知；部分没价格 = 数字带圆点。列表里的成本列窄，满 1 万美元不显示分 */
const costText = (s: Sum, narrow = false) =>
  s.unpriced > 0 && s.cost === 0 ? "未知" : narrow && s.cost >= 10_000 ? "$" + Math.round(s.cost).toLocaleString("en-US") : fUsd(s.cost);
const partialTip = "有的模型还没有公开价格，那部分记为未知，不当 0";
const when = (ms: number) => `${fMD(new Date(ms))} ${fTime(new Date(ms))}`;
/** 短码取末尾 8 位：Codex 的线程 id 是按时间生成的，开头几位同一时段都一样 */
const shortId = (id: string) => id.replace(/[^0-9a-z]/gi, "").slice(-8) || id.slice(-8);

interface Item { t: TaskRow; s: Sum }

// 供应商跨客户端，查询某个模型时不能把同一任务里其他模型的用量也算上。
export function matchTask(t: TaskRow, needle: string): TaskRow | null {
  if (!needle) return t;
  const family = /^(智谱|智谱ai|智谱 glm|glm|zhipu|z\.ai)$/.test(needle) ? /(?:^|[^a-z])glm(?:$|[^a-z])/i
    : /^mini[ -]?max$/.test(needle) ? /(?:^|[^a-z])mini[ -]?max(?:$|[^a-z])/i : null;
  if (!family && [t.project, PLATFORM_NAME[t.platform], t.id].some(x => x.toLowerCase().includes(needle))) return t;
  const models = t.models.filter(m => family ? family.test(m.model) : m.model.toLowerCase().includes(needle));
  return models.length ? { ...t, models } : null;
}

/** 一行任务。memo：点"再显示"、展开某一行时，其余几百行不重画（之前越点越卡） */
const TaskLine = memo(function TaskLine({ it, max, showIcon, open, onToggle }: { it: Item; max: number; showIcon: boolean; open: boolean; onToggle: (key: string) => void }) {
  const { t, s } = it;
  const key = t.platform + t.id;
  const models = [...t.models].sort((a, b) => b.cost - a.cost || tokTotal(b.tok) - tokTotal(a.tok));
  const name = t.project || PLATFORM_NAME[t.platform];
  // 开平方：一两个特别大的任务不至于把其余的压成一个点
  const share = max > 0 ? s.cost / max : 0;
  // 项目名太长被截断时，悬停看全名
  const [nameRef, nameTip] = useClipTip<HTMLSpanElement>(name);
  return (
    <div className={`task${open ? " open" : ""}${showIcon ? " ic" : ""}`} data-platform={t.platform}>
      <button className="task-row" aria-expanded={open} onClick={() => onToggle(key)}>
        {showIcon && <PlatformIcon id={t.platform} size={18} />}
        <span className="t-main">
          <span ref={nameRef} className={`t-name${t.project ? "" : " anon"}`} data-tip={nameTip}>{name}</span>
          <span className="t-meta num" data-tip={`${PLATFORM_NAME[t.platform]} · ${t.id}\n开始 ${when(t.firstMs)}\n最近 ${when(t.lastMs)}`}>{when(t.firstMs)} · {shortId(t.id)}</span>
        </span>
        <span className="t-bar" aria-hidden="true">
          <span className="fill" style={{ "--w": Math.sqrt(share) } as CSSProperties}>
            {models.filter(m => m.cost > 0).map((m, i) => <i key={m.model} className={`m${Math.min(i, 3)}`} style={{ flexGrow: m.cost }} />)}
          </span>
        </span>
        <span className="t-tok num" data-tip={tokTip(s.tok)}><TokNum t={s.tok} /></span>
        <span className="t-cost num" data-tip={[s.cost >= 10_000 ? fUsd(s.cost) : null, s.unpriced > 0 && s.cost > 0 ? partialTip : null].filter(Boolean).join("\n") || undefined}>{costText(s, true)}{s.unpriced > 0 && s.cost > 0 && <i className="dot" />}</span>
      </button>
      <div className="t-detail" aria-hidden={!open}>
        <div className="t-detail-in">
          {models.map((m, i) => {
            const ms: Sum = { tok: m.tok, cost: m.cost, unpriced: m.unpriced };
            return (
              <div key={m.model} className="t-model">
                <span className={`msw m${Math.min(i, 3)}`} />
                <span className="mn">{m.model}</span>
                <span className="mb"><i style={{ "--w": s.cost > 0 ? m.cost / s.cost : 0 } as CSSProperties} className={`m${Math.min(i, 3)}`} /></span>
                <span className="t-tok num" data-tip={tokTip(m.tok)}><TokNum t={m.tok} /></span>
                <span className="t-cost num">{costText(ms, true)}</span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
});

/** 浏览器预览参数：sort=cost 按成本排，expand=1 展开第一个多模型任务 */
const demo = typeof window !== "undefined" && !("__TAURI_INTERNALS__" in window) ? demoParams() : null;

export function TasksPage({ data, filter, onFilter, reading = [], progress = {}, sources = SOURCES }: { data: TasksData | null; filter: TaskFilter; onFilter: (f: TaskFilter) => void; reading?: SourceId[]; progress?: Partial<Record<SourceId, number>>; sources?: SourceId[] }) {
  const [sort, setSort] = useState<Sort>(demo?.get("sort") === "cost" ? "cost" : "recent");
  const [open, setOpen] = useState<string | null>(null);
  const [shown, setShown] = useState(PAGE);
  // 搜索：在项目名、平台名、模型名、会话 id 里找（只在已经取到的任务里过滤，不重新读盘）
  const [q, setQ] = useState("");
  const fseg = useRef<HTMLDivElement>(null);
  const sseg = useRef<HTMLDivElement>(null);
  const srcKey = sources.join();
  if (filter !== "all" && !sources.includes(filter)) filter = "all";
  useIndicator(fseg, filter, sources.length);
  useIndicator(sseg, sort);

  const items = useMemo<Item[]>(() => {
    const needle = q.trim().toLowerCase();
    const list: Item[] = [];
    for (const task of data?.tasks ?? []) {
      if (!sources.includes(task.platform) || (filter !== "all" && task.platform !== filter)) continue;
      const t = matchTask(task, needle);
      if (t) list.push({ t, s: sumOf(t) });
    }
    list.sort(sort === "recent" ? (a, b) => b.t.firstMs - a.t.firstMs || b.t.lastMs - a.t.lastMs : (a, b) => b.s.cost - a.s.cost || tokTotal(b.s.tok) - tokTotal(a.s.tok));
    return list;
  }, [data, filter, sort, q, srcKey]); // eslint-disable-line react-hooks/exhaustive-deps
  const total = useMemo(() => items.reduce<Sum>((a, it) => ({ tok: addTok(a.tok, it.s.tok), cost: a.cost + it.s.cost, unpriced: a.unpriced + it.s.unpriced }), { tok: ZERO, cost: 0, unpriced: 0 }), [items]);
  const max = useMemo(() => Math.max(0, ...items.map(it => it.s.cost)), [items]);
  useEffect(() => {
    if (demo?.get("expand") !== "1") return;
    const it = items.find(x => x.t.models.length > 1);
    if (it) setOpen(it.t.platform + it.t.id);
  }, [data]); // eslint-disable-line react-hooks/exhaustive-deps

  const since = (p: SourceId) => data?.since[p];
  const inScope = filter === "all" ? sources : [filter];
  const readingHere = inScope.filter(p => reading.includes(p));
  const sinceTip = inScope
    .map(p => (readingHere.includes(p) ? `${PLATFORM_NAME[p]} 正在读取${progress[p] != null ? ` ${progress[p]}%` : ""}` : since(p) ? `${PLATFORM_NAME[p]} 从 ${fMD(parseDay(since(p)!))} 起` : null))
    .filter(Boolean)
    .concat("更早的会话日志已被清掉，只有逐日总数")
    .join("\n");
  const pick = (f: TaskFilter) => { onFilter(f); setOpen(null); setShown(PAGE); };
  const toggle = useCallback((key: string) => setOpen(o => (o === key ? null : key)), []);
  // 首次读取还没读出任务：统计显示"—"，不显示 0（读完才知道有多少）
  const pending = !data || (readingHere.length > 0 && items.length === 0);
  // 只有一个平台在首次读取、又有进度时，空状态带上百分比
  const pctHere = readingHere.length === 1 ? progress[readingHere[0]] : undefined;
  const pickSort = (s: Sort) => { setSort(s); setOpen(null); setShown(PAGE); };

  return (
    <>
      <div className="tasks-h">
        {/* 只连了一个平台："全部"和它是同一份，不放筛选 */}
        {sources.length > 1 && (
          <div className="seg pf" ref={fseg} role="group" aria-label="平台">
            <span className="ind" />
            <button aria-pressed={filter === "all"} onClick={() => pick("all")}>全部</button>
            {sources.map(p => (
              <button key={p} aria-pressed={filter === p} aria-label={PLATFORM_NAME[p]} data-tip={PLATFORM_NAME[p]} onClick={() => pick(p)}><PlatformIcon id={p} size={15} /></button>
            ))}
          </div>
        )}
        <input className="t-search" type="search" placeholder="搜索" value={q} spellCheck={false} aria-label="搜索任务"
          data-tip={"按项目、模型或会话 id 找\n搜智谱或 MiniMax 只计匹配模型"} onChange={e => { setQ(e.target.value); setOpen(null); setShown(PAGE); }} onKeyDown={e => { if (e.key === "Escape" && q) { e.stopPropagation(); setQ(""); } }} />
        <div className="seg" ref={sseg} role="group" aria-label="排序">
          <span className="ind" />
          <button aria-pressed={sort === "recent"} onClick={() => pickSort("recent")} data-tip="按开始时间">最近</button>
          <button aria-pressed={sort === "cost"} onClick={() => pickSort("cost")} data-tip="按估算成本">最贵</button>
        </div>
      </div>
      <div className="stats tasks-stats">
        <div className="stat" data-tip={sinceTip}><span className="k">任务</span><span className="v num">{pending ? "—" : items.length.toLocaleString("en-US")}</span></div>
        <div className="stat" data-tip={tokTip(total.tok)}><span className="k">token</span><span className="v num">{pending ? "—" : <TokNum t={total.tok} />}</span></div>
        <div className="stat" data-tip={[inScope.includes("grok") ? "按各平台用量估算，Grok Build 采用本机报告值" : "按公开 API 价格折算，不是账单", total.unpriced > 0 ? partialTip : null].filter(Boolean).join("\n")}><span className="k">成本估算</span><span className="v num">{pending ? "—" : costText(total)}</span></div>
      </div>
      <div className="rule c" />
      {items.length === 0 ? (
        <section className="empty-state compact" data-tip={sinceTip}>
          <EmptyIcon kind="wait" />
          <h4>{q.trim() ? "没有匹配的任务" : readingHere.length ? (pctHere != null ? `正在读取 ${pctHere}%` : "正在读取") : "还没有任务记录"}</h4>
        </section>
      ) : (
        <div className="tasks">
          {items.slice(0, shown).map(it => (
            <TaskLine key={it.t.platform + it.t.id} it={it} max={max} showIcon={filter === "all"} open={open === it.t.platform + it.t.id} onToggle={toggle} />
          ))}
          {items.length > shown && <button className="pill-btn quiet more" onClick={() => setShown(n => n + PAGE)}>再显示 {Math.min(PAGE, items.length - shown)} 个</button>}
        </div>
      )}
    </>
  );
}
