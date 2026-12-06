// 动效小部件：只动 transform / opacity（交给合成线程），时长按真实时间算，自动跟随屏幕刷新率。
import { useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { reducedMotion } from "../lib/hooks";

const SLOT_EASE = "cubic-bezier(.32, .72, 0, 1)";

/**
 * 翻牌槽：k 变了（换平台、换额度窗口）时，旧内容整块移出、新内容整块移入，两者首尾相接、不交叉淡化，所以没有重影。
 * k 不变时内容原地更新（例如倒计时每分钟变一次，不播动画）。dir > 0 往上翻，< 0 往下翻。
 */
export function Slot({ k, dir = 1, delay = 0, className, children }: { k: string; dir?: number; delay?: number; className?: string; children: ReactNode }) {
  const [st, setSt] = useState({ k, gen: 0, out: [] as { id: number; node: ReactNode }[] });
  const last = useRef<ReactNode>(children);
  const box = useRef<HTMLSpanElement>(null);
  const dirRef = useRef(dir);
  if (st.k !== k) {
    // 渲染期间调整状态（React 支持的写法）：把上一次显示的内容留下来做"移出"
    dirRef.current = dir;
    setSt(s => ({ k, gen: s.gen + 1, out: [...s.out, { id: s.gen, node: last.current }] }));
  }
  useLayoutEffect(() => { last.current = children; });
  useLayoutEffect(() => {
    if (st.gen === 0) return;
    const el = box.current;
    const nw = el?.lastElementChild as HTMLElement | null;
    const old = nw?.previousElementSibling as HTMLElement | null;
    const done = (id: number) => setSt(s => ({ ...s, out: s.out.filter(o => o.id !== id) }));
    const oldId = st.out[st.out.length - 1]?.id;
    if (!nw || !old || oldId == null) return;
    if (reducedMotion()) { done(oldId); return; }
    const s = dirRef.current < 0 ? -1 : 1, o: KeyframeAnimationOptions = { duration: 460, delay, easing: SLOT_EASE, fill: "both" };
    const from = getComputedStyle(old).transform;
    old.getAnimations().forEach(a => a.cancel());
    old.animate([{ transform: from === "none" ? "none" : from }, { transform: `translateY(calc(${-s} * (100% + 6px)))` }], o);
    nw.animate([{ transform: `translateY(calc(${s} * (100% + 6px)))` }, { transform: "none" }], o);
    // 按时间收尾（窗口在后台时动画会暂停，不能等 finished）
    const t = window.setTimeout(() => done(oldId), delay + 520);
    return () => window.clearTimeout(t);
  }, [st.gen]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <span ref={box} className={`slot${className ? " " + className : ""}`}>
      {st.out.map(o => <span key={o.id}>{o.node}</span>)}
      <span key={st.gen}>{children}</span>
    </span>
  );
}

/**
 * 分段控件的滑动指示块：朝哪边走，哪边的边先到（拉伸），另一边晚 40ms 跟上（收拢）。
 * 容器里放一个 .ind，选中的按钮带 aria-selected / aria-pressed。尺寸变化时直接对齐，不播动画。
 */
export function useIndicator(ref: RefObject<HTMLElement | null>, selected: string, layout: string | number = "") {
  const prev = useRef<number | null>(null);
  const place = (animate: boolean) => {
    const box = ref.current;
    const ind = box?.querySelector<HTMLElement>(":scope > .ind");
    const btn = box?.querySelector<HTMLElement>(":scope > [aria-selected=true], :scope > [aria-pressed=true]");
    if (!box || !ind || !btn) return;
    const L = btn.offsetLeft, R = box.clientWidth - L - btn.offsetWidth;
    const instant = !animate || prev.current == null || reducedMotion();
    if (instant) ind.style.transition = "none";
    else {
      const lead = ".34s var(--ease-spring)", lag = ".5s var(--ease-spring) .04s";
      ind.style.transition = L > prev.current! ? `right ${lead}, left ${lag}` : `left ${lead}, right ${lag}`;
    }
    ind.style.left = `${L}px`;
    ind.style.right = `${R}px`;
    prev.current = L;
    if (instant) { void ind.offsetWidth; ind.style.transition = ""; }
  };
  // 选中项变了：滑过去
  useLayoutEffect(() => place(true), [selected]); // eslint-disable-line react-hooks/exhaustive-deps
  // 按钮的宽度变了（标签栏放不下时收紧了名字）：直接对齐
  useLayoutEffect(() => place(false), [layout]); // eslint-disable-line react-hooks/exhaustive-deps
  // 容器尺寸变了、字体加载完：直接对齐（只在真的变了时，免得打断正在播的滑动）
  useLayoutEffect(() => {
    const box = ref.current;
    if (!box) return;
    let w = box.clientWidth;
    const ro = new ResizeObserver(() => { if (box.clientWidth !== w) { w = box.clientWidth; place(false); } });
    ro.observe(box);
    void document.fonts?.ready.then(() => place(false));
    return () => ro.disconnect();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
}
