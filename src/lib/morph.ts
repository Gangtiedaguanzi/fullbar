// 换页过渡（12-06 重做）：不再整页交叉淡化，而是把新旧两页按"区块"对上，逐块决定怎么换。
//
// 为什么：两页整页同时半透明时，凡是两页不一样的地方（数字、字号、错开 1px 的行）都会叠成两份（残影）；
// 改成先出后进又会整块变暗（闪）。数学上，同一块地方要从内容 A 换成内容 B，只有"瞬间换"既不叠影也不变暗。
// 所以规则是：
//   · 两页都有、位置相同的块：原地不动，内容直接换（数字、颜色瞬间变成新的）。
//   · 两页都有、位置变了的块：内容直接换，整块从旧位置滑到新位置（FLIP：先量后动，只动 transform）。
//   · 标了 data-swap="blend"、而且两页里几何完全相同的纯图形块（活动日历）：新的在旧的上面淡入，只是颜色渐变，不会叠影。
//   · 只有旧页有、新页那块地方是空的：淡出。只有新页有、旧页那块地方是空的：淡入。
//   · 只有一页有、但另一页在同一块地方有别的内容：直接换（不叠）。
//
// 约定（docs/dev/page-transitions.md）：页面的直接子元素自动算区块（按 标签.类名 起名，两页同名就算同一块）；
// 想让一个容器里的子块分别对齐，就给子块标 data-block="名字"（容器本身不再算一块，没标名字的其余子元素自动算块）。
// 只动 opacity / transform（合成线程），可以被连点打断：打断时先把正在播的动画定格成当前值，下一次从眼前的样子接着走。
// 系统"减少动态效果"时全部直接换。

export interface Block { name: string; el: HTMLElement; r: DOMRect; op: number; page: HTMLElement }

/** 位置 / 尺寸差在这之内算"没动"（亚像素取整误差） */
const TOL = 1.5;
/** 两块重叠超过这么多（宽、高都要）才算"同一块地方" */
const OVERLAP = 4;

export const MORPH = {
  /** 位置变了的块滑过去 */
  move: 260,
  /** 淡入（新块进到空地方、blend 的新图在旧图上淡入） */
  fadeIn: 180,
  /** 淡出（旧块那块地方空出来了） */
  fadeOut: 110,
  ease: "cubic-bezier(.32, .72, 0, 1)",
};

/** 引擎自己起的动画（打断时只定格这些，不碰页面里别的过渡） */
const live = new Set<Animation>();

const box = (el: HTMLElement) => el.getBoundingClientRect();

/** 元素相对页的实际不透明度（自己和祖先的 opacity 连乘，直到页为止）；看不见的是 0 */
function visOpacity(el: HTMLElement, page: HTMLElement) {
  let op = 1;
  for (let e: HTMLElement | null = el; e && e !== page.parentElement; e = e.parentElement) {
    const cs = getComputedStyle(e);
    if (cs.display === "none") return 0;
    op *= +cs.opacity;
  }
  return getComputedStyle(el).visibility === "hidden" ? 0 : op;
}

const nameOf = (el: Element) => el.tagName.toLowerCase() + Array.from(el.classList).map(c => "." + c).join("");

/** 一页里的区块（见文件头的约定）。看不见、没有面积的不算 */
export function blocksOf(page: HTMLElement): Block[] {
  const out: Block[] = [];
  const walk = (parent: Element, path: string) => {
    const seen = new Map<string, number>();
    for (const c of Array.from(parent.children) as HTMLElement[]) {
      const named = c.dataset.block;
      if (!named && c.querySelector("[data-block]")) { walk(c, path + nameOf(c) + "/"); continue; }
      const base = named ?? path + nameOf(c);
      const k = seen.get(base) ?? 0;
      seen.set(base, k + 1);
      const r = box(c);
      if (r.width < 1 || r.height < 1) continue;
      out.push({ name: k ? `${base}#${k}` : base, el: c, r, op: visOpacity(c, page), page });
    }
  };
  walk(page, "");
  return out;
}

/** 块里图形的几何（每个看得见的子元素相对块的位置和大小）：两页一样才允许 blend */
export function geomSig(el: HTMLElement) {
  const o = box(el);
  const parts: string[] = [`${Math.round(o.width)}x${Math.round(o.height)}`];
  const all = el.querySelectorAll<HTMLElement>("*");
  // 块里藏着的部分（aria-hidden，例如每天视图下的周柱）不算；旧页整页带 aria-hidden，只看块以内的祖先
  const hidden = (e: Element) => { for (let x: Element | null = e; x && x !== el; x = x.parentElement) if (x.getAttribute("aria-hidden") === "true") return true; return false; };
  for (let i = 0; i < all.length && i < 800; i++) {
    const e = all[i];
    if (hidden(e)) continue;
    const r = box(e);
    parts.push(`${Math.round((r.left - o.left) * 2)},${Math.round((r.top - o.top) * 2)},${Math.round(r.width * 2)},${Math.round(r.height * 2)}`);
  }
  return parts.join(";");
}

const near = (a: DOMRect, b: DOMRect) => Math.abs(a.left - b.left) <= TOL && Math.abs(a.top - b.top) <= TOL;
const overlaps = (a: DOMRect, b: DOMRect) =>
  Math.min(a.right, b.right) - Math.max(a.left, b.left) >= OVERLAP && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) >= OVERLAP;

export interface MorphOptions {
  /** 减少动态效果：全部直接换 */
  reduced?: boolean;
  /** 慢放倍数（预览里 slow=5） */
  slow?: number;
}

/** 把引擎正在播的动画定格成当前值（写进内联样式）再停掉：连点时下一次从眼前的样子接着走 */
function settle(pages: HTMLElement[]) {
  for (const a of Array.from(live)) {
    const t = (a.effect as KeyframeEffect | null)?.target as HTMLElement | null;
    if (t && pages.some(p => p.contains(t))) {
      try { a.commitStyles(); } catch { /* 元素已不在页面里 */ }
      a.cancel();
      live.delete(a);
    }
  }
}

/**
 * 从旧页（olds，最后一个是刚离开的那页，前面是连点时还没卸掉的更早的页）换到新页 to。
 * 调用时新页已经排好版（在 useLayoutEffect 里调，画出来之前），旧页还在 DOM 里、和新页叠在同一位置。
 * 返回的 Promise 在所有动画播完后 resolve（被下一次换页打断时 reject），之后就可以卸掉旧页。
 */
export function morph(to: HTMLElement, olds: HTMLElement[], opt: MorphOptions = {}): Promise<void> {
  settle(olds);
  const slow = opt.slow && opt.slow > 0 ? opt.slow : 1;
  const animate = !opt.reduced && typeof to.animate === "function";
  const from = olds[olds.length - 1];
  // 旧页里眼下还看得见的块（更早的页里只剩正在淡出、或垫在 blend 下面的块）
  const oldBlocks = olds.flatMap(p => blocksOf(p)).filter(b => b.op > 0.01);
  const fresh = blocksOf(to);
  for (const p of olds) p.style.visibility = "hidden";
  const keep = new Set<Block>();
  const used = new Set<Block>();
  const anims: Animation[] = [];
  const run = (el: HTMLElement, frames: Keyframe[], ms: number, fill: FillMode) => {
    const a = el.animate(frames, { duration: ms * slow, easing: MORPH.ease, fill });
    live.add(a);
    const drop = () => live.delete(a);
    a.finished.then(drop, drop);
    anims.push(a);
  };
  if (animate) {
    for (const n of fresh) {
      // 只有起了名字的块（data-block）能跨位置对上、滑过去；自动块（分隔线之类按类名对上的）位置不同就当作不同的块
      const m = oldBlocks.find(o => o.page === from && o.name === n.name && !used.has(o) && (!!n.el.dataset.block || near(o.r, n.r)));
      if (m) {
        used.add(m);
        if (n.el.dataset.swap === "blend" && m.el.dataset.swap === "blend" && geomSig(n.el) === geomSig(m.el)) {
          // 纯图形、几何完全一样：新图在旧图上淡入（颜色渐变）。旧图连同垫在它下面的同一张图（连点时）都留着
          for (const o of oldBlocks) if (o.name === n.name && geomSig(o.el) === geomSig(n.el)) keep.add(o);
          run(n.el, [{ opacity: 0 }, { opacity: 1 }], MORPH.fadeIn, "backwards");
          continue;
        }
        const dx = m.r.left - n.r.left, dy = m.r.top - n.r.top;
        if (Math.abs(dx) > TOL || Math.abs(dy) > TOL) run(n.el, [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], MORPH.move, "backwards");
        // 旧块正淡入到一半（连点）：新块从同样的透明度接着走，不跳到不透明
        if (m.op < 0.99) run(n.el, [{ opacity: m.op }, { opacity: 1 }], MORPH.fadeIn * (1 - m.op), "backwards");
        continue;
      }
      const under = oldBlocks.filter(o => overlaps(o.r, n.r));
      // 旧页这块地方是空的：淡入；有别的内容：直接换（12-06 用户试过"先消失再淡入"，定了直接换）
      if (!under.length) run(n.el, [{ opacity: 0 }, { opacity: 1 }], MORPH.fadeIn, "backwards");
    }
    // 旧块：没被新块对上、新页那块地方又是空的，才淡出（从眼下的透明度往下走）；其余直接藏起来
    for (const o of oldBlocks) {
      if (keep.has(o)) { o.el.style.visibility = "visible"; continue; }
      if (used.has(o) || fresh.some(n => overlaps(o.r, n.r))) { o.el.style.visibility = "hidden"; continue; }
      o.el.style.visibility = "visible";
      run(o.el, [{ opacity: o.op }, { opacity: 0 }], MORPH.fadeOut * Math.max(0.3, o.op), "forwards");
    }
  }
  if (!anims.length) return Promise.resolve();
  return Promise.all(anims.map(a => a.finished)).then(() => undefined);
}

/**
 * 一排按钮里各项挪了位置（标签栏收紧时只有当前页显示名字，换页时别的标签会左右挪）：从旧位置滑到新位置。
 * before：挪之前量的各项左边位置（key → left）。
 */
export function flipRow(items: HTMLElement[], before: Map<string, number>, key: (el: HTMLElement) => string, opt: MorphOptions = {}) {
  if (opt.reduced || !items[0] || typeof items[0].animate !== "function") return;
  const slow = opt.slow && opt.slow > 0 ? opt.slow : 1;
  for (const el of items) {
    const was = before.get(key(el));
    if (was == null) continue;
    el.getAnimations().forEach(a => { if (live.has(a)) { a.cancel(); live.delete(a); } });
    const dx = was - box(el).left;
    if (Math.abs(dx) < 0.5) continue;
    const a = el.animate([{ transform: `translateX(${dx}px)` }, { transform: "none" }], { duration: MORPH.move * slow, easing: MORPH.ease, fill: "backwards" });
    live.add(a);
    const drop = () => live.delete(a);
    a.finished.then(drop, drop);
  }
}
