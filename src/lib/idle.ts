import { useLayoutEffect, useRef } from "react";
import type { Desktop, Setup } from "../types";
import { onPanelHover } from "./bridge";
import { emit } from "@tauri-apps/api/event";

declare const __FULLBAR_QA__: boolean;
type Trace = (reason: string, armed: boolean) => void;

export function idleDelay(d: Desktop, open: boolean, welcome: boolean, connect: Setup["connect"], update: Setup["update"]["state"]) {
  return !open || welcome || d.panelPinned || connect === "waiting" || update === "downloading" ? 0 : d.idleMinutes * 60_000;
}

/** 只在指针离开面板后计时，未经过面板直接从托盘打开也要计时。 */
export function watchIdle(panel: HTMLElement, delay: number, close: () => void, trace?: Trace) {
  let inside = panel.matches(":hover");
  let timer = 0;
  let alive = true;
  const editing = () => panel.contains(document.activeElement) && document.activeElement?.matches("input,textarea,select,[contenteditable=true]");
  const reset = (reason: Event | string) => {
    window.clearTimeout(timer);
    if (!alive) return;
    const armed = !!delay && !inside && !editing();
    trace?.(typeof reason === "string" ? reason : reason.type, armed);
    if (!armed) return;
    timer = window.setTimeout(() => {
      if (alive && !inside && !editing()) {
        trace?.("due", false);
        close();
      }
    }, delay);
  };
  const hover = (over: boolean) => { inside = over; reset(over ? "enter" : "leave"); };
  const enter = () => hover(true);
  const leave = () => hover(false);
  const blur = () => queueMicrotask(() => reset("focusout"));
  const keys = ["keydown", "wheel", "scroll", "pointerdown", "focusin"] as const;
  panel.addEventListener("pointerenter", enter);
  panel.addEventListener("pointerleave", leave);
  panel.addEventListener("focusout", blur);
  for (const type of keys) window.addEventListener(type, reset, true);
  // macOS 在应用失去前台时偶尔不派发 pointerleave，用现有鼠标观察器校正。
  const unsubscribe = onPanelHover(hover);
  reset("start");
  return () => {
    alive = false;
    trace?.("stop", false);
    window.clearTimeout(timer);
    panel.removeEventListener("pointerenter", enter);
    panel.removeEventListener("pointerleave", leave);
    panel.removeEventListener("focusout", blur);
    for (const type of keys) window.removeEventListener(type, reset, true);
    void unsubscribe.then(off => off());
  };
}

export function useIdlePanel(delay: number, generation: number, close: () => void, revision = 0) {
  const callback = useRef(close);
  // 在同一次提交中先清掉旧窗口的计时，再让回调指向新窗口。
  useLayoutEffect(() => { callback.current = close; });
  useLayoutEffect(() => {
    const panel = document.querySelector<HTMLElement>(".panel-shell");
    if (!panel || !delay) return;
    const trace: Trace | undefined = __FULLBAR_QA__
      ? (reason, armed) => { void emit("qa-idle", [Date.now(), generation, revision, delay, reason, armed]); }
      : undefined;
    return watchIdle(panel, delay, () => callback.current(), trace);
  }, [delay, generation, revision]);
}
