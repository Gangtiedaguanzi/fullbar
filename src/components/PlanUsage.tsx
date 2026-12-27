import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../lib/bridge";
import { demoParams } from "../lib/params";
import { useNow } from "../lib/hooks";
import { fMD, fTime } from "../lib/format";
import { quotaPace } from "../lib/insights";

const PLANS = {
  minimax: { name: "MiniMax", host: "api.minimax.cn", key: "M Plan 订阅 Key" },
  glm: { name: "智谱 GLM", host: "open.bigmodel.cn", key: "Coding Plan API Key" },
};
type Plan = keyof typeof PLANS;
type Action = "inspect" | "connect" | "refresh" | "disconnect";
interface Slot { minutes: number; remaining: number | null; resetMs: number | null }
interface Reading { windows: Slot[]; observedMs: number }
const pending = new Map<Plan, Promise<Reading | null>>();
const samples = new Map<Plan, Reading>();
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
    if (action === "disconnect") samples.delete(provider);
    if (action === "connect" || action === "refresh") {
      const now = Date.now();
      samples.set(provider, { observedMs: now, windows: [
        { minutes: 300, remaining: provider === "glm" ? 48 : 92, resetMs: now + 2 * 3600000 },
        { minutes: 10080, remaining: provider === "glm" ? 63 : 81, resetMs: now + 3 * 86400000 },
      ] });
    }
    return Promise.resolve(samples.get(provider) ?? null);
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
  const stale = observed > now || now - observed > 900000 || (resetMs != null && resetMs <= now);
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
  const [reading, setReading] = useState<Reading | null>(null);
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
  useEffect(() => {
    if (open) void act("inspect");
    else setEditing(false);
    return () => { ++seq.current; };
  }, [id, open]);

  return <>
    <div className="cl-row plain">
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

export function PlanUsage({ open }: { open: boolean }) {
  const now = useNow();
  return <div className="cl" role="group" aria-label="中国区订阅余量">
    <PlanRow id="minimax" now={now} open={open} />
    <PlanRow id="glm" now={now} open={open} />
  </div>;
}
