import { useContext, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../lib/bridge";
import { demoParams } from "../lib/params";
import { useNow } from "../lib/hooks";
import { fMD, fTime } from "../lib/format";
import { quotaPace } from "../lib/insights";
import { PlanReadings, demoPlans, example, notifyExample, staleSlot, type AgentId, type Reading, type Slot } from "../lib/subscriptions";

const PLANS = {
  minimax: { name: "MiniMax", host: "api.minimax.cn", key: "M Plan 订阅 Key" },
  glm: { name: "智谱 GLM", host: "open.bigmodel.cn", key: "Coding Plan API Key" },
};
type Plan = keyof typeof PLANS;
type Action = "inspect" | "connect" | "refresh" | "disconnect";
const pending = new Map<Plan, Promise<Reading | null>>();
const sample = () => !isTauri() || demoParams().has("sample");
function query(provider: Plan, action: Action, key?: string): Promise<Reading | null> {
  const active = pending.get(provider);
  // 页面重新挂载时等正在进行的请求结束，再读一次进程内状态。
  // 刷新限流或断网后原连接仍在，应允许用户断开，不自动重试网络。
  if (action === "inspect" && active) {
    const inspect = () => query(provider, "inspect");
    return active.then(inspect, inspect);
  }
  if (sample()) {
    const id = provider === "glm" ? "zcode" : "minimax";
    if (action === "disconnect") demoPlans[id] = null;
    if (action === "connect" || action === "refresh") demoPlans[id] = example(id);
    if (action !== "inspect") notifyExample();
    return Promise.resolve(demoPlans[id] ?? null);
  }
  const request = invoke<Reading | null>("plan_usage", { provider, action, key: key ?? null });
  if (action !== "inspect") {
    pending.set(provider, request);
    const done = () => { if (pending.get(provider) === request) pending.delete(provider); };
    request.then(done, done);
  }
  return request;
}

const time = (ms: number) => fMD(new Date(ms)) + " " + fTime(new Date(ms));
function SlotValue({ slot, observed, now }: { slot: Slot; observed: number; now: number }) {
  const { minutes, remaining, resetMs } = slot;
  const stale = staleSlot(slot, observed, now);
  const pace = remaining == null ? null : quotaPace({ windowMinutes: minutes, resetsAtMs: resetMs, usedPercent: 100 - remaining }, observed, now);
  const tip = [`读取于 ${time(observed)}`, resetMs ? `${time(resetMs)} 重置` : null].filter(Boolean).join(" · ")
    + (pace ? `\n每小时 ${+pace.perHour.toFixed(2)}% · ${pace.emptyAt ? "预计 " + time(pace.emptyAt) + " 耗尽" : "预计可用至重置"}` : "");
  return <span data-tip={tip}>{minutes === 300 ? "5 小时" : "本周"} {stale ? "待刷新" : remaining === null ? "不限" : Math.round(remaining * 10) / 10 + "%"}</span>;
}

const errors: Record<string, string> = {
  unauthorized: "密钥或权限无效", invalid: "检查密钥", limited: "稍后再试", busy: "查询中", ambiguous: "多组额度",
};

function PlanRow({ id, now, open }: { id: Plan; now: number; open: boolean }) {
  const { name, host, key } = PLANS[id];
  const snapshot = useContext(PlanReadings)[id === "glm" ? "zcode" : id];
  const [reading, setReading] = useState<Reading | null>(snapshot ?? null);
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const seq = useRef(0);
  const input = useRef<HTMLInputElement>(null);
  const demo = sample();
  const act = async (action: Action) => {
    const gen = ++seq.current;
    const value = action === "connect" && !demo ? input.current?.value.trim() : undefined;
    if (input.current) input.current.value = "";
    setBusy(true); setError("");
    try {
      const result = await query(id, action, value);
      if (gen !== seq.current) return;
      setReading(result);
      setEditing(false);
    } catch (e) {
      if (gen !== seq.current) return;
      if (e === "unauthorized") setReading(null);
      setError(typeof e === "string" && Object.prototype.hasOwnProperty.call(errors, e) ? errors[e] : "查询失败");
    } finally {
      if (gen === seq.current) setBusy(false);
    }
  };
  // 断开后立刻切回设置，窗口的最新读数可能比重新挂载晚一步到。
  useEffect(() => {
    if (snapshot !== undefined) setReading(snapshot);
  }, [snapshot]);
  useEffect(() => {
    if (!open) setEditing(false);
    // 首帧就显示已知读数。只有冷启动或正在请求时才需要等进程状态。
    else if (snapshot === undefined || pending.has(id)) void act("inspect");
    else {
      setBusy(false);
      setError("");
    }
    return () => { ++seq.current; };
  }, [id, open]);

  return <>
    <div className="cl-row plain" role="group" aria-label={name + " 订阅余量"} tabIndex={-1}>
      <span className="cl-name">{name}<em>订阅余量</em></span>
      <span className="cl-val num" aria-live="polite">
        {error ? <em>{error}</em> : reading?.windows.map(slot => <SlotValue key={slot.minutes} slot={slot} observed={reading.observedMs} now={Math.max(now, Date.now())} />)}
        {reading ? <>
          <button className="mini-btn" disabled={busy} onClick={() => void act("refresh")} aria-label={name + " 刷新"}>{busy ? "查询中" : "刷新"}</button>
          <button className="mini-btn quiet" onClick={() => void act("disconnect")} aria-label={name + " 断开"} data-tip="清除本次运行的密钥和额度">断开</button>
        </> : <button className="mini-btn" disabled={busy} aria-expanded={editing} aria-label={name + " 查询"}
          onClick={() => { setEditing(!editing); setError(""); }}>{editing ? "取消" : "查询"}</button>}
      </span>
    </div>
    {editing && open && <div className="plan-editor">
      <span className="cl-val" id={"notice-" + id}>{demo ? "示例数据 · 不输入密钥，不联网" : `密钥仅发往 ${host} · 手动查询 · 断开或退出即清除`}</span>
      <form className="key-form" onSubmit={e => { e.preventDefault(); if (!busy) void act("connect"); }}>
        {!demo && <input type="password" ref={input} aria-label={name + " " + key} aria-describedby={"notice-" + id}
          placeholder={key} spellCheck={false} autoComplete="off" required minLength={8} maxLength={512} disabled={busy} />}
        <button className="pill-btn" disabled={busy}>{busy ? "查询中" : demo ? "查看示例" : "连接查询"}</button>
      </form>
    </div>}
  </>;
}

export function PlanUsage({ open, focus }: { open: boolean; focus?: AgentId }) {
  const now = useNow();
  const group = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open || !focus) return;
    const row = group.current?.querySelectorAll<HTMLElement>(".cl-row")[focus === "minimax" ? 0 : 1];
    row?.scrollIntoView({ block: "center" });
    row?.focus({ preventScroll: true });
  }, [focus, open]);
  return <div ref={group} className="cl" role="group" aria-label="中国区订阅余量">
    <PlanRow id="minimax" now={now} open={open} />
    <PlanRow id="glm" now={now} open={open} />
  </div>;
}
