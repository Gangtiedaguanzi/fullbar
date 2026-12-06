import type { PlatformView } from "../lib/view";
import { balanceLevel, connectedSources, headline, isConnected, limitTag, PLATFORM_NAME, QUOTA_STATE_LABEL, QUOTA_STATE_TIP, quotaLevel, quotaStale, readPct, SOURCES, stateLabel } from "../lib/view";
import { refresh } from "../lib/bridge";
import { fDur, moneyParts } from "../lib/format";
import type { SourceId } from "../types";
import { Battery, EmptyIcon, Lower, when } from "./PlatformPage";
import { PlatformIcon } from "./PlatformIcon";

type Views = Record<SourceId, PlatformView | null>;

/** 一张平台卡：图标 + 名字；大数字（剩余或余额）+ 倒计时；电池。点一下进该平台页。 */
function PlatformCard({ id, v, onOpen }: { id: SourceId; v: PlatformView | null; onOpen: (id: SourceId) => void }) {
  let main;
  let side: string | null = null;
  let tip: string | undefined;
  let battery = true;
  let level: string | undefined;
  let tag: string | null = null;
  let dim = false;
  const t = v ? headline(v) : null;
  if (!v) {
    main = <span className="n st">即将支持</span>;
  } else if (v.off) {
    main = <span className="n st">{QUOTA_STATE_LABEL.off}</span>;
    tip = "没有授权读这个平台的本机记录\n在设置里打开";
    battery = id !== "ds";
  } else if (id === "ds") {
    battery = false;
    const b = v.balance;
    if (!b && !v.found && !v.keySaved) {
      main = <span className="n st">未找到</span>;
    } else if (b) {
      const m = moneyParts(b.amount, b.currency);
      main = <span className="n num"><small className="cur">{m.sym}</small>{m.n}</span>;
      const bl = balanceLevel(b);
      side = bl ? `余额${bl.word}` : "余额";
      level = bl?.level;
    } else {
      main = <span className="n st">{v.keySaved ? stateLabel("ds", v.quotaState) || "—" : v.quotaState === "loading" ? QUOTA_STATE_LABEL.loading : QUOTA_STATE_LABEL["no-key"]}</span>;
      tip = QUOTA_STATE_TIP.ds?.[v.keySaved ? v.quotaState : "no-key"];
    }
  } else if (v.primary && t) {
    // 卡片和胶囊显示同一个额度（本周和 5 小时里剩得少的那个，见 headline）；不是每周的窗口旁边标短名（5 小时更紧、或只有 5 小时额度的档位）
    dim = quotaStale(v);
    main = <span className={`n num${dim ? " dim" : ""}`}>{t.remaining}<small>%</small></span>;
    const dur = t.inferred ? "已重置" : t.leftMs != null ? fDur(t.leftMs) : null;
    side = dim ? stateLabel(id, v.quotaState) : t.remaining <= 0 ? ["用完", dur].filter(Boolean).join(" · ") : dur;
    tag = t !== v.primary || (t.windowMinutes ?? 1e9) < 7 * 1440 ? limitTag(t) : null;
    level = dim ? undefined : quotaLevel(t.remaining);
    const staleTip = dim ? QUOTA_STATE_TIP[id]?.[v.quotaState] ?? "额度记录不是最新的\n用一次就会刷新" : null;
    tip = [v.primary, ...v.others].map(l => `${l.label}剩余 ${l.remaining}%${l.inferred ? "（已重置）" : l.resetsAtMs ? `，${when(l.resetsAtMs)} 重置` : ""}`)
      .concat(staleTip ? [staleTip] : []).join("\n");
  } else if (!v.found) {
    main = <span className="n st">未找到</span>;
  } else if (readPct(v) != null) {
    // 首次读取、额度还没出来：状态词 + 进度（有额度时照常显示额度，进度在平台页的"累计"格）
    main = <span className="n st">读取中</span>;
    side = `${readPct(v)}%`;
    tip = "正在读取本机日志，读完自动显示";
  } else {
    const s = v.quotaState;
    main = <span className="n st">{s === "ok" || s === "loading" ? "—" : QUOTA_STATE_LABEL[s]}</span>;
    tip = QUOTA_STATE_TIP[id]?.[s];
  }
  return (
    <button className="pc" data-platform={id} data-level={level} onClick={() => onOpen(id)} data-tip={tip} aria-label={`${PLATFORM_NAME[id]}，打开`}>
      <span className="h"><PlatformIcon id={id} size={16} />{PLATFORM_NAME[id]}</span>
      <span className="row">{main}{side && <span className={`t num${dim ? " st" : ""}`}>{tag && <b className="wl">{tag}</b>}{side}</span>}</span>
      {battery ? <Battery w={t} /> : <span className="battery-sp" />}
    </button>
  );
}

export function OverviewPage({ all, views, onOpen }: { all: PlatformView | null; views: Views; onOpen: (id: SourceId) => void }) {
  // 一个平台都没找到（刚装好、本机还没有 AI 编程工具）：一张引导，不摆四张"未找到"的空卡
  if (SOURCES.every(id => views[id] && !isConnected(views[id]))) {
    return (
      <section className="empty-state" data-tip={"支持 Codex、Claude Code、Antigravity、DeepSeek\n装好并用过一次后点重新扫描\nDeepSeek 也可以只在它的页面里填 API key"}>
        <EmptyIcon kind="search" />
        <h4>还没找到 AI 编程工具</h4>
        <button className="pill-btn" onClick={() => void refresh("overview")}>重新扫描</button>
      </section>
    );
  }
  const ids = connectedSources(views);
  return (
    <>
      {/* 只连两个平台：两张卡上下各占一整行（横向长条），把四宫格第二行的空位用掉；三个、四个照旧两列 */}
      <div className={`grid4 n${ids.length}`}>
        {ids.map(id => <PlatformCard key={id} id={id} v={views[id]} onOpen={onOpen} />)}
      </div>
      {all && <Lower v={all} />}
    </>
  );
}
