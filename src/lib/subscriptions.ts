import { createContext, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauri } from "./bridge";
import { demoParams } from "./params";
import type { Snapshots, SourceId } from "../types";

export interface Slot { minutes: number; remaining: number | null; resetMs: number | null }
export interface Reading { windows: Slot[]; observedMs: number }
export type AgentId = "minimax" | "zcode";
type Plans = Partial<Record<AgentId, Reading | null>>;
// 直接复用窗口已读取的两项订阅，包含未显示平台的连接。这里不传密钥。
export const PlanReadings = createContext<Plans>({});
export const isAgent = (id: string): id is AgentId => id === "zcode" || id === "minimax";
export const staleSlot = (s: Slot, observed: number, now: number) =>
  observed > now || now - observed >= 900000 || (s.resetMs != null && s.resetMs <= now);

export function example(id: AgentId, now = Date.now()): Reading {
  return { observedMs: now, windows: [
    { minutes: 300, remaining: id === "zcode" ? 48 : 92, resetMs: now + 2 * 3600000 },
    { minutes: 10080, remaining: id === "zcode" ? 63 : 81, resetMs: now + 3 * 86400000 },
  ] };
}

export const demoPlans: Plans = {};
const sampleMode = () => !isTauri() || demoParams().has("sample");
// 隔离 QA 不能调用正式的订阅命令。用同源通道同步虚构读数，不写 localStorage。
let previewChannel: BroadcastChannel | undefined;
export function notifyExample() {
  window.dispatchEvent(new Event("plan-change"));
  previewChannel?.postMessage(demoPlans);
}
export function usePlanReadings() {
  const [plans, setPlans] = useState<Plans>(() => {
    if (!sampleMode()) return {};
    const q = demoParams();
    for (const id of ["zcode", "minimax"] as const) {
      if (demoPlans[id] === undefined && ["normal", "stale", "plan"].includes(q.get(id) ?? "")) {
        demoPlans[id] = example(id, Date.now() - (q.get(id) === "stale" ? 901000 : 0));
      }
    }
    return { ...demoPlans };
  });
  useEffect(() => {
    if (sampleMode()) {
      const read = () => setPlans({ ...demoPlans });
      window.addEventListener("plan-change", read);
      if (isTauri() && typeof BroadcastChannel !== "undefined") {
        previewChannel = new BroadcastChannel("fullbar-sample-plans");
        previewChannel.onmessage = ({ data }) => { Object.assign(demoPlans, data); read(); };
      }
      return () => {
        window.removeEventListener("plan-change", read);
        previewChannel?.close();
        previewChannel = undefined;
      };
    }
    // 两个窗口只接收变化通知，再读进程内结果。没有密钥，不触发联网。
    let generation = 0, alive = true;
    const read = () => {
      const seq = ++generation;
      void invoke<Plans>("plan_readings").then(data => {
        if (alive && seq === generation) setPlans(data);
      }, () => { if (alive && seq === generation) setPlans({}); });
    };
    const ready = listen("plan-change", read);
    void ready.then(read, read);
    return () => { alive = false; void ready.then(stop => stop(), () => {}); };
  }, []);
  return plans;
}

// 先按记录授权过滤，再叠加用户主动连接的订阅。只有订阅时不能把本机记录重新带回来。
export function withPlans(visible: Snapshots, raw: Snapshots, plans: Plans, hidden: SourceId[], now: number): Snapshots {
  const out = { ...visible };
  for (const id of ["minimax", "zcode"] as const) {
    const reading = plans[id], base = raw[id];
    if (!base || !reading || hidden.includes(id)) continue;
    const slots = reading.windows.filter(s => !staleSlot(s, reading.observedMs, now));
    const limits = slots.flatMap(s => s.remaining == null ? [] : [{
      id: s.minutes === 300 ? "five_hour" : "weekly", label: s.minutes === 300 ? "5 小时" : "本周",
      usedPercent: 100 - s.remaining, windowMinutes: s.minutes, resetsAtMs: s.resetMs,
    }]);
    const local = out[id];
    out[id] = {
      ...(local ?? { ...base, status: "missing", balanceOnly: true, days: [], cumulative: null, latestModel: null,
        coverageStart: null, progress: null, scannedAtMs: null, failedFiles: 0 }),
      plan: id === "zcode" ? "GLM Coding Plan" : "M Plan",
      limits, quotaState: slots.length ? "ok" : "waiting", quotaObservedMs: reading.observedMs,
      unlimitedCredits: slots.length > 0 && !limits.length,
    };
  }
  return out;
}
