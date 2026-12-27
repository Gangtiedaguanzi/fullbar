import { demoParams } from "./params";
import { EMPTY_SNAPSHOTS } from "./platforms";
import { useEffect, useRef, useState } from "react";
import type { Setup, Snapshots, SourceId, UiState } from "../types";
import { type Backdrop, getBackdrop, getSetup, onSetup, getCapsulePlatform, getSnapshots, getUiState, onBackdrop, onCapsulePlatform, onPanelAnim, onSnapshot, onUiState, setCapsulePlatform } from "./bridge";

export const reducedMotion = () =>
  typeof window !== "undefined" &&
  (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches || demoParams().has("still"));

/**
 * 弹簧动画的数值（仿苹果默认弹簧：response 0.5s、阻尼 0.86，几乎不回弹）。
 * 目标值变化时从当前值（连同当前速度）平滑过渡过去；系统"减少动态效果"时直接跳到目标值。
 * 首次渲染不动画；给了 from（例如切页时上一页的值）就从 from 走到目标值。
 * 按真实经过的时间（dt）积分：60Hz 和 160Hz 屏上速度一样，刷新率高只是更顺。
 */
export function useSpring(target: number, response = 0.5, damping = 0.86): number {
  const [v, setV] = useState(target);
  const s = useRef({ x: target, vel: 0, raf: 0, last: 0 });
  useEffect(() => {
    const st = s.current;
    cancelAnimationFrame(st.raf);
    if (reducedMotion()) { st.x = target; st.vel = 0; setV(target); return; }
    const k = (2 * Math.PI / response) ** 2, c = (4 * Math.PI * damping) / response;
    st.last = performance.now();
    const step = (t: number) => {
      const dt = Math.min(0.032, Math.max(0, (t - st.last) / 1000));
      st.last = t;
      st.vel += (-k * (st.x - target) - c * st.vel) * dt;
      st.x += st.vel * dt;
      if (Math.abs(st.x - target) < 0.02 && Math.abs(st.vel) < 0.05) {
        st.x = target; st.vel = 0; setV(target);
        return;
      }
      setV(st.x);
      st.raf = requestAnimationFrame(step);
    };
    st.raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(st.raf);
  }, [target, response, damping]);
  return v;
}

export type PanelPhase = "closed" | "open" | "closing";

/** 启动很早时后台还没就绪，取界面状态会失败：隔 1 秒再取，最多 10 次 */
function getUiStateRetry(tries = 10): Promise<UiState> {
  return getUiState().catch(e => (tries > 1 ? new Promise<UiState>(r => setTimeout(() => r(getUiStateRetry(tries - 1)), 1000)) : Promise.reject(e)));
}

/** 面板窗口的开合阶段：跟着后台的 panel-open / panel-close 事件走（窗口先以收起样子出现，再长开）。
 *  anchor：胶囊中心在面板里的横向位置（CSS 像素），展开 / 收起从那里长出、缩回 */
export function usePanelPhase(): [PanelPhase, boolean, number | null] {
  const [phase, setPhase] = useState<PanelPhase>("closed");
  const [above, setAbove] = useState(false);
  const [anchor, setAnchor] = useState<number | null>(null);
  useEffect(() => {
    let alive = true;
    let off: (() => void) | undefined;
    // 先渲染一帧"收起"，下一帧再切到"展开"，过渡才会播
    let frame = 0;
    let updated = false;
    const open = () => {
      frame = requestAnimationFrame(() => { frame = requestAnimationFrame(() => { if (alive) setPhase("open"); }); });
    };
    getUiStateRetry().then(s => {
      if (!alive || updated) return;
      setAbove(s.panelAbove);
      if (s.panelVisible) open();
    }).catch(() => {});
    onPanelAnim((isOpen, ab, an) => {
      if (!alive) return;
      updated = true;
      cancelAnimationFrame(frame);
      if (isOpen) {
        if (ab != null) setAbove(ab);
        if (an != null) setAnchor(an);
        // 先回到"收起"（不带过渡，瞬间挪到胶囊现在的位置），再长开；不然会从上次胶囊所在的地方长出来
        setPhase("closed");
        open();
      } else {
        setPhase("closing");
      }
    }).then(f => (alive ? (off = f) : f()));
    return () => { alive = false; cancelAnimationFrame(frame); off?.(); };
  }, []);
  return [phase, above, anchor];
}

export function useSnapshots(): Snapshots | null {
  const [snaps, setSnaps] = useState<Snapshots | null>(null);
  useEffect(() => {
    let alive = true;
    let off: (() => void) | undefined;
    getSnapshots().then(s => alive && setSnaps(s)).catch(() => {});
    onSnapshot((id, s) => alive && setSnaps(prev => ({ ...(prev ?? EMPTY_SNAPSHOTS), [id]: s })))
      .then(f => (alive ? (off = f) : f()));
    return () => { alive = false; off?.(); };
  }, []);
  return snaps;
}

/** 胶囊显示的平台：跟随面板最后看的平台页（总览不改变），两个窗口之间同步 */
export function useCapsulePlatform(): [SourceId, (id: SourceId) => void] {
  const [id, setId] = useState<SourceId>(getCapsulePlatform);
  useEffect(() => onCapsulePlatform(setId), []);
  const set = (x: SourceId) => { setCapsulePlatform(x); setId(x); };
  return [id, set];
}

export function useUiState(): [UiState | null, (u: UiState) => void] {
  const [ui, setUi] = useState<UiState | null>(null);
  useEffect(() => {
    let alive = true;
    let off: (() => void) | undefined;
    // 先订阅再拿初值。读取期间到达的事件优先，防止旧初值覆盖刚隐藏的平台。
    let updated = false;
    onUiState(s => { if (alive) { updated = true; setUi(s); } }).then(f => {
      if (!alive) return f();
      off = f;
      getUiStateRetry().then(s => { if (alive && !updated) setUi(s); }).catch(() => {});
    });
    return () => { alive = false; off?.(); };
  }, []);
  return [ui, setUi];
}

/** 每 30 秒刷新一次"现在"，让倒计时走起来。窗口重新显示、拿到焦点时马上刷新一次：
 *  窗口藏着时 WebKit / WebView2 会放慢计时器，刚打开面板那一刻倒计时可能是几分钟前的 */
export function useNow(intervalMs = 30_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const tick = () => setNow(Date.now());
    const id = window.setInterval(tick, intervalMs);
    const onVis = () => { if (document.visibilityState === "visible") tick(); };
    document.addEventListener("visibilitychange", onVis);
    window.addEventListener("focus", tick);
    return () => {
      window.clearInterval(id);
      document.removeEventListener("visibilitychange", onVis);
      window.removeEventListener("focus", tick);
    };
  }, [intervalMs]);
  return now;
}

/** 面板背景（壁纸模糊图）：先取一次已有的，之后跟着后台推送更新 */
export function useBackdrop(): Backdrop | null {
  const [b, setB] = useState<Backdrop | null>(null);
  useEffect(() => {
    let off: (() => void) | undefined;
    let alive = true;
    getBackdrop().then(x => { if (alive && x) setB(x); }).catch(() => {});
    onBackdrop(x => setB(x)).then(f => { if (alive) off = f; else f(); });
    return () => { alive = false; off?.(); };
  }, []);
  return b;
}

/** 欢迎页 / 设置页：检测到的工具、授权、开机启动、Claude 连接进度、更新（后台变化时推 setup 事件） */
export function useSetup(): Setup | null {
  const [setup, setSetup] = useState<Setup | null>(null);
  useEffect(() => {
    let alive = true;
    let off: (() => void) | undefined;
    let updated = false;
    const get = (tries: number): void => {
      if (!alive || updated) return;
      getSetup().then(s => { if (alive && !updated) setSetup(s); }).catch(() => {
        if (alive && tries > 1) window.setTimeout(() => get(tries - 1), 1000);
      });
    };
    onSetup(s => { if (alive) { updated = true; setSetup(s); } }).then(f => {
      if (!alive) return f();
      off = f;
      get(10);
    });
    return () => { alive = false; off?.(); };
  }, []);
  return setup;
}
