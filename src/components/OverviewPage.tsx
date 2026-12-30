import { useRef, type KeyboardEvent, type ReactNode } from "react";
import type { PlatformView } from "../lib/view";
import { agyLastReading, balanceLevel, connectedSources, headline, limitTag, QUOTA_STATE_TIP, quotaLevel, quotaStale, readPct, stateLabel, tokTotal } from "../lib/view";
import { PLATFORM_NAME, PLATFORMS } from "../lib/platforms";
import { fDate, fDur, fTime, fTok, moneyParts, parseDay, tokStr } from "../lib/format";
import { useSpring } from "../lib/hooks";
import type { SourceId } from "../types";
import { Ring } from "./Capsule";
import { Slot, useIndicator } from "./Motion";
import { EmptyIcon, isFirstRead, Lower, TokNum, when } from "./PlatformPage";
import { PlatformIcon } from "./PlatformIcon";

interface Props {
  all: PlatformView | null;
  views: Record<SourceId, PlatformView | null>;
  focus: SourceId | null;
  onFocus: (id: SourceId) => void;
  onOpen: (id: SourceId) => void;
}

/** 近 30 天用量。无记录留空，确实为零时只画基线。 */
function MiniUsage({ days }: Pick<PlatformView, "days">) {
  const daily = days.slice(-30).map(({ day, tok }) => ({ day, value: tok && tokTotal(tok) }));
  const peak = Math.max(1, ...daily.map(d => d.value ?? 0));
  return (
    <span className="mini-usage" aria-hidden="true" data-tip="近 30 天每日用量，按本平台峰值缩放">
      {daily.map(({ day, value }) => (
        <span key={day} data-tip={`${fDate(parseDay(day))}\n${value == null ? "无记录" : tokStr(value) + " token"}`}>
          {value != null && <i style={{ height: value ? `max(2px, ${value / peak * 100}%)` : 1 }} />}
        </span>
      ))}
    </span>
  );
}

/** 主卡和快切共用读数口径。仅紧凑位缩写大额余额，完整金额保留在提示中。 */
function reading(id: SourceId, v: PlatformView) {
  const name = PLATFORM_NAME[id];
  const t = headline(v);
  let main: ReactNode;
  let compact: ReactNode;
  let side: string | null = null;
  let level: string | undefined;
  let tag: string | null = null;
  let description = "";
  let note: string | undefined;
  let dim = false;

  if (!PLATFORMS[id].quota && !v.plan) {
    main = <span className="n num"><TokNum t={v.d1} /></span>;
    side = v.partial ? "今日 · 记录不全" : "今日用量";
    description = `今日 ${tokStr(v.d1 ? tokTotal(v.d1) : null)} token`;
    note = v.partial ? "记录不全" : id === "minimax" || id === "zcode" ? "本机用量 · 订阅未连接" : PLATFORMS[id].quotaSourceTip;
  } else if (id === "ds" && v.balance) {
    const b = v.balance;
    const { sym, n } = moneyParts(b.amount, b.currency);
    const currency = <small className="cur">{sym}</small>;
    main = <span className="n num">{currency}{n}</span>;
    if (Math.abs(b.amount) >= 1000) {
      const short = fTok(b.amount);
      compact = <span className="n num">{currency}{short.n}{short.u && <small>{short.u}</small>}</span>;
    }
    const bl = balanceLevel(b);
    side = bl ? `余额${bl.word}` : "余额";
    description = `${side} ${sym}${n}`;
    level = bl?.level;
  } else if (t) {
    dim = quotaStale(v);
    main = <span className={`n num${dim ? " dim" : ""}`}>{t.remaining}<small>%</small></span>;
    level = dim ? undefined : quotaLevel(t.remaining);
    tag = t !== v.primary || (t.windowMinutes ?? Infinity) < 7 * 1440 ? limitTag(t) : null;
    description = `${t.label}剩余 ${t.remaining}%`;
    if (dim) {
      const last = agyLastReading(v);
      side = last?.label ?? stateLabel(id, v.quotaState);
      note = last ? `${side} · ${last.time}` : side;
    } else {
      const reset = !t.inferred && t.resetsAtMs != null ? new Date(t.resetsAtMs) : null;
      const duration = t.inferred ? "已重置" : t.leftMs != null ? fDur(t.leftMs) : null;
      const at = reset ? `${fDate(reset).split(" ").pop()} ${fTime(reset)} 重置` : null;
      side = [t.remaining === 0 && "用完", duration, at].filter(Boolean).join(" · ");
      note = reset ? `${when(reset.getTime())} 重置` : side;
    }
  } else {
    const progress = readPct(v);
    const state = id === "ds" && !v.keySaved && v.quotaState !== "loading" && v.quotaState !== "off" ? "no-key" : v.quotaState;
    // Codex 没有额度记录时也会标 loading，只有日志仍在扫描才显示读取进度。
    if (id === "codex" && !v.scanning && (state === "ok" || state === "loading")) {
      description = "暂无额度";
      note = "本机日志里还没有额度记录";
    } else if (id !== "ds" && progress != null) {
      description = "读取中";
      side = `${progress}%`;
      note = "正在读取本机日志，读完自动显示";
    } else {
      description = stateLabel(id, state) || "—";
      note = QUOTA_STATE_TIP[id]?.[state];
    }
    main = <span className="n st">{description}</span>;
  }
  const tip = [`${name} · ${description}`, note?.split("\n")[0]].filter(Boolean).join("\n");
  return { id, v, name, main, compact: compact ?? main, wide: compact != null, level, dim, side, tag, tip, remaining: t?.remaining ?? null };
}

type Reading = ReturnType<typeof reading>;

/** 弹簧只让圆环重绘。没有百分比时保留同位置的图标，0% 只画轨道。 */
function Emblem({ item, size }: { item: Reading; size: number }) {
  const pct = useSpring(item.remaining ?? 0);
  return (
    <span className="ring" data-stale={item.dim} style={{ width: size, height: size }}>
      {item.remaining != null && <Ring size={size} stroke={Math.round(size / 12)} pct={item.remaining === 0 ? null : pct} />}
      <PlatformIcon id={item.id} size={Math.round(size * .46)} />
    </span>
  );
}

function OverviewSwitch({ items, active, onFocus }: { items: Reading[]; active: Reading; onFocus: Props["onFocus"] }) {
  const nav = useRef<HTMLDivElement>(null);
  useIndicator(nav, active.id, items.map(item => item.id).join());
  const move = (e: KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    const next = (index + (e.key === "ArrowRight" ? 1 : -1) + items.length) % items.length;
    onFocus(items[next].id);
    nav.current?.querySelectorAll("button")[next]?.focus();
  };
  return (
    <div className="tabs overview-switch" data-many={items.length > 6} ref={nav} role="group" aria-label="焦点平台">
      <span className="ind" aria-hidden="true" />
      {items.map((item, index) => (
        <button className="pc" key={item.id} data-platform={item.id} data-level={item.level}
          aria-pressed={item.id === active.id} aria-label={item.tip.replace("\n", "，")} data-tip={item.tip}
          onClick={() => onFocus(item.id)} onKeyDown={e => move(e, index)}>
          <PlatformIcon id={item.id} size={22} />{item.compact}
        </button>
      ))}
    </div>
  );
}

export function OverviewPage({ all, views, focus, onFocus, onOpen }: Props) {
  const ids = connectedSources(views);
  const items = ids.map(id => reading(id, views[id]!));
  const item = items.find(a => a.id === focus) ?? items[0];
  if (!item) return null;
  const { id, v } = item;
  const readingDays = isFirstRead(v);
  // 仅连接订阅时没有任务和每日用量。右侧只展示官方返回的另一档有效额度。
  const other = headline(v) === v.primary ? v.short : v.primary;
  return (
    <>
      <div className="grid4" key={ids.join()} data-single={items.length === 1}>
        <button className="spotlight" data-focus={id} data-level={item.level} onClick={() => onOpen(id)}
          data-tip={item.tip} aria-label={`${item.tip.replace("\n", "，")}，打开详情`}>
          <Emblem item={item} size={items.length === 1 ? 142 : 112} />
          <span className="overview-reading" data-wide={item.wide}>
            <span className="overview-name">{item.name}</span>
            <Slot k={id} className="overview-number">{item.main}</Slot>
            <span className="overview-meta num">{item.tag && <b>{item.tag}</b>}{item.side}</span>
          </span>
          {v.balanceOnly && v.plan ? (
            <span className="overview-trend" data-tip={PLATFORMS[id].quotaSourceTip}>
              <span className="overview-meta">{other ? other.label + "剩余" : "订阅"}</span>
              {other ? <span className="n num">{other.remaining}<small>%</small></span>
                : <span className="overview-name">{v.plan}</span>}
              {other?.leftMs != null && <span className="overview-meta num">{fDur(other.leftMs)}后重置</span>}
            </span>
          ) : (
            <span className="overview-trend" data-tip={readingDays ? "第一次读取本机日志，读完自动显示" : v.balanceOnly ? "未授权记录用量" : "近 30 天已记录的 token 总数"}>
              <span className="overview-meta">近 30 天用量</span>
              <span className="n num">{readingDays ? "读取中" : <TokNum t={v.d30} />}</span>
              <MiniUsage days={readingDays ? [] : v.days} />
            </span>
          )}
        </button>
        {items.length > 1 && <OverviewSwitch items={items} active={item} onFocus={onFocus} />}
      </div>
      {all ? <Lower v={all} /> : (
        <section className="empty-state"><EmptyIcon kind="search" /><h4>暂无本机用量</h4></section>
      )}
    </>
  );
}
