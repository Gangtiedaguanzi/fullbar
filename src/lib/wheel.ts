// 胶囊上用滚轮切换平台（按标签栏顺序循环）：每个滚轮事件算一下要切几格。

export interface WheelState {
  /** 这一段累计的滚动量（像素） */
  acc: number;
  /** 上一个滚轮事件的时间 */
  at: number;
  /** 上一次切换的时间 */
  last: number;
  /** 这次手势已经切过了（Mac 用） */
  locked: boolean;
  /** 上一次切换的方向（Mac 用） */
  dir: number;
  /** 切过以后最快的速度，和它之后最慢的速度（Mac 用：认"惯性衰减完又加速" = 新的一下） */
  peak: number;
  trough: number;
  /** 同上，按单个事件的原始增量算 */
  rawPeak: number;
  rawTrough: number;
}

export const newWheelState = (): WheelState => ({
  acc: 0, at: -Infinity, last: -Infinity, locked: false, dir: 0, peak: 0, trough: 0, rawPeak: 0, rawTrough: 0,
});

export const isMac = () => typeof navigator !== "undefined" && /Mac/.test(navigator.userAgent);

/**
 * 给 wheelStep 的时间。Mac 用事件自己的时间戳（WebKit 取的是系统产生这个事件的时间）：页面忙的时候积下的事件
 * 会挤在一起处理，按处理时间算，间隔被压短，像是突然加速。Windows 照旧用处理时的时间（已验收，不动）。
 */
export const wheelTime = (e: { timeStamp: number }, mac: boolean) =>
  mac && Number.isFinite(e.timeStamp) && e.timeStamp > 0 ? e.timeStamp : performance.now();

/** Mac：事件之间停过这么久，就是新的一次滚动 */
const MAC_GAP_MS = 200;
/** Mac：切过以后至少隔这么久才可能认出"新的一下"（防止同一下里速度起伏切两格） */
const MAC_MIN_INTERVAL_MS = 250;

/** 衰减到峰值一半以下以后又明显变大（≥ 谷底 × 2 + 4） */
const reAccelerated = (v: number, peak: number, trough: number) => trough <= peak / 2 && v >= trough * 2 + 4;

/**
 * 返回这次滚轮事件要切几格：0、1 或 -1。
 * Windows（已验收，保持原样）：累计满 40 像素切一格，两次至少隔 220ms，停 300ms 清零。
 * Mac：一下只切一格。鼠标慢慢滚一格在 WebKit 里只有约 4 像素，所以满 4 像素就切，切过就锁住。解锁有两种：
 * - 停下 200ms（鼠标一格一格滚、两次轻扫之间停了一下）；
 * - 触控板：松手后的惯性是一长串越来越小的事件，接着再扫一下时事件不会断（手指一放上去系统就停掉惯性，
 *   马上接上新的一串），等不到 200ms 的空档。所以切过 250ms 后，事件反了方向，或者衰减到峰值一半以下后
 *   又明显变大，就当成新的一下。惯性本身只减不增，尾巴里 1、2 像素的抖动也够不上。
 *   "变大"要两样都满足：单个事件的增量，和按离上一个事件的时间折算的速度（每 16ms 多少像素，间隔按 8–64ms 算）。
 *   只看增量：WebKit 忙的时候会把几帧合成一个事件，增量是几帧之和，像突然加速；只看速度：时间戳要是不准、
 *   挤在一起的事件间隔被压短，也像突然加速。两种情况不会同时把两样都抬上去。
 * 网页拿不到系统的手势阶段（手指按下 / 惯性开始），只能这样从增量的走势看。
 */
export function wheelStep(w: WheelState, dx: number, dy: number, now: number, mac: boolean): number {
  if (!mac) {
    if (now - w.at > 300) w.acc = 0;
    w.at = now;
    w.acc += dy || dx;
    if (Math.abs(w.acc) < 40 || now - w.last < 220) return 0;
    const step = w.acc > 0 ? 1 : -1;
    w.acc = 0;
    w.last = now;
    return step;
  }
  const d = Math.abs(dy) >= Math.abs(dx) ? dy : dx;
  const raw = Math.abs(d);
  const dt = now - w.at;
  /** 速度：每 16ms 多少像素 */
  const v = (raw * 16) / Math.min(64, Math.max(8, dt));
  if (dt > MAC_GAP_MS) {
    w.acc = 0;
    w.locked = false;
  }
  w.at = now;
  if (w.locked) {
    const fresh =
      now - w.last >= MAC_MIN_INTERVAL_MS &&
      ((raw >= 2 && Math.sign(d) === -w.dir) ||
        (reAccelerated(v, w.peak, w.trough) && reAccelerated(raw, w.rawPeak, w.rawTrough)));
    if (!fresh) {
      if (v > w.peak) w.peak = w.trough = v;
      else if (v < w.trough) w.trough = v;
      if (raw > w.rawPeak) w.rawPeak = w.rawTrough = raw;
      else if (raw < w.rawTrough) w.rawTrough = raw;
      return 0;
    }
    w.locked = false;
    w.acc = 0;
  }
  w.acc += d;
  if (Math.abs(w.acc) < 4) return 0;
  const step = w.acc > 0 ? 1 : -1;
  w.locked = true;
  w.dir = step;
  w.last = now;
  w.peak = w.trough = v;
  w.rawPeak = w.rawTrough = raw;
  w.acc = 0;
  return step;
}
