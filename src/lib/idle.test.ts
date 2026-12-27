// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, createElement, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import { DEFAULT_DESKTOP } from "./bridge";
import { idleDelay, useIdlePanel, watchIdle } from "./idle";

describe("面板闲置收起", () => {
  const d = DEFAULT_DESKTOP;
  let panel: HTMLElement;
  let stop: () => void;
  const close = vi.fn();
  beforeEach(() => {
    vi.useFakeTimers();
    close.mockClear();
    document.body.innerHTML = '<main><input/><textarea></textarea></main>';
    panel = document.querySelector("main")!;
    stop = watchIdle(panel, 60_000, close);
  });
  afterEach(() => { stop(); vi.useRealTimers(); });
  it("默认一分钟，支持五分钟和从不，面板关闭或受保护时不计时", () => {
    expect(idleDelay(d, true, false, "idle", "idle")).toBe(60_000);
    expect(idleDelay({ ...d, idleMinutes: 5 }, true, false, "idle", "idle")).toBe(300_000);
    expect(idleDelay({ ...d, idleMinutes: 0 }, true, false, "idle", "idle")).toBe(0);
    expect(idleDelay({ ...d, panelPinned: true }, true, false, "idle", "idle")).toBe(0);
    expect(idleDelay(d, false, false, "idle", "idle")).toBe(0);
    expect(idleDelay(d, true, true, "idle", "idle")).toBe(0);
    expect(idleDelay(d, true, false, "waiting", "idle")).toBe(0);
    expect(idleDelay(d, true, false, "idle", "downloading")).toBe(0);
  });
  it("从托盘打开且指针在外，满 60 秒仅收起一次", () => {
    vi.advanceTimersByTime(59_999);
    expect(close).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(close).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(120_000);
    expect(close).toHaveBeenCalledTimes(1);
  });
  it("临近到期时改档、重开或固定，旧计时不会关闭新面板", () => {
    stop();
    panel.className = "panel-shell";
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const root = createRoot(panel);
    function Timer({ delay, generation, revision }: { delay: number; generation: number; revision: number }) {
      useIdlePanel(delay, generation, () => close(generation), revision);
      // 旧计时恰好在这次布局提交和普通 effect 清理之间到期。
      useLayoutEffect(() => { vi.advanceTimersByTime(1); }, [delay, generation]);
      return null;
    }
    const render = (delay: number, generation: number, revision = 0) =>
      act(() => root.render(createElement(Timer, { delay, generation, revision })));
    try {
      render(60_000, 1);
      vi.advanceTimersByTime(59_998);
      render(300_000, 1);
      vi.advanceTimersByTime(299_998);
      render(300_000, 3);
      vi.advanceTimersByTime(299_998);
      render(0, 3);
      vi.advanceTimersByTime(300_000);
      render(300_000, 3);
      vi.advanceTimersByTime(299_998);
      expect(close).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
      expect(close).toHaveBeenCalledExactlyOnceWith(3);
      // 连续换档又切回，前端可能只看到最后一次状态。不能沿用旧计时。
      close.mockClear();
      render(60_000, 3, 1);
      vi.advanceTimersByTime(59_998);
      render(60_000, 3, 3);
      vi.advanceTimersByTime(59_999);
      expect(close).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
      expect(close).toHaveBeenCalledExactlyOnceWith(3);
    } finally {
      act(() => root.unmount());
      vi.unstubAllGlobals();
    }
  });
  it("悬停暂停，离开、键盘和滚动都重新计满一分钟", () => {
    vi.advanceTimersByTime(59_000);
    panel.dispatchEvent(new Event("pointerenter"));
    vi.advanceTimersByTime(150_000);
    for (const type of ["pointerleave", "wheel", "keydown", "scroll"]) {
      panel.dispatchEvent(new Event(type));
      vi.advanceTimersByTime(59_999);
      expect(close).not.toHaveBeenCalled();
    }
    vi.advanceTimersByTime(1);
    expect(close).toHaveBeenCalledTimes(1);
  });
  it("聚焦输入框不收起，退出编辑后恢复，关闭再开不继承上次计时", async () => {
    const input = panel.querySelector("input")!;
    input.focus();
    vi.advanceTimersByTime(120_000);
    expect(close).not.toHaveBeenCalled();
    input.blur();
    await Promise.resolve();
    vi.advanceTimersByTime(59_000);
    stop();
    stop = watchIdle(panel, 60_000, close);
    vi.advanceTimersByTime(59_999);
    expect(close).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(close).toHaveBeenCalledTimes(1);
  });
});
