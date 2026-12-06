import { describe, expect, it } from "vitest";
import { newWheelState, wheelStep, wheelTime } from "./wheel";

/** 按 [时间, dy] 依次喂事件，返回非零的切换 */
const run = (events: [number, number][], mac: boolean) => {
  const w = newWheelState();
  return events.map(([t, dy]) => wheelStep(w, 0, dy, t, mac)).filter(s => s !== 0);
};

describe("wheelStep (Mac)", () => {
  it("一格慢速鼠标滚轮（约 4 像素）就切一格", () => {
    expect(run([[0, 4]], true)).toEqual([1]);
    expect(run([[0, -4]], true)).toEqual([-1]);
  });

  it("一格一格慢慢滚（间隔超过 200ms），每格切一次", () => {
    expect(run([[0, 4], [400, 4], [800, 4]], true)).toEqual([1, 1, 1]);
  });

  it("触控板一次轻扫连同惯性（一长串、间隔 16ms）只切一格", () => {
    const swipe: [number, number][] = [];
    let d = 30;
    for (let t = 0; t < 1500; t += 16) {
      swipe.push([t, Math.max(1, Math.round(d))]);
      d *= 0.95;
    }
    expect(run(swipe, true)).toEqual([1]);
  });

  it("两次轻扫之间停过 200ms 以上，各切一格", () => {
    expect(run([[0, 10], [16, 10], [32, 10], [400, -10], [416, -10]], true)).toEqual([1, -1]);
  });

  it("不到 4 像素的轻微滚动不切", () => {
    expect(run([[0, 1], [16, 1], [32, 1]], true)).toEqual([]);
  });

  /**
   * 触控板一次轻扫：手指在板上 `push` 帧（增量从小到 peak），松手后惯性每帧衰减到 0.94 倍、到不足 0.5 像素为止。
   * 返回 [时间, dy]；`frame` 是帧间隔（16ms = 60Hz，8ms = 120Hz）。
   */
  const swipe = (t0: number, dir: 1 | -1, peak = 30, frame = 16, push = 6): [number, number][] => {
    const out: [number, number][] = [];
    let t = t0;
    for (let i = 1; i <= push; i++, t += frame) out.push([t, dir * Math.max(1, Math.round((peak * i) / push))]);
    for (let d = peak * 0.94; d >= 0.5; d *= 0.94, t += frame) out.push([t, dir * Math.max(1, Math.round(d))]);
    return out;
  };
  /** 几次轻扫接连做：后一次在 starts[i] 开始时，前一次的惯性当场停（手指一放上去系统就停掉惯性） */
  const swipes = (...list: [number, 1 | -1, number?, number?][]) =>
    list.flatMap(([t0, dir, peak, frame], i) => swipe(t0, dir, peak, frame).filter(([t]) => i + 1 >= list.length || t < list[i + 1][0]));

  it("连着轻扫三下，后一下在前一下的惯性还没停时就开始：每下切一格", () => {
    // 之前的写法要停 200ms 才解锁，惯性和下一下接成一长串，只切第一格（用户报的问题）
    expect(run(swipes([0, 1], [450, 1], [900, 1]), true)).toEqual([1, 1, 1]);
  });

  it("120Hz 屏幕（事件间隔 8ms、每次增量减半）连着轻扫，也是每下一格", () => {
    expect(run(swipes([0, 1, 15, 8], [450, 1, 15, 8], [900, 1, 15, 8]), true)).toEqual([1, 1, 1]);
  });

  it("惯性里往回扫：切回去一格", () => {
    expect(run(swipes([0, 1], [400, -1]), true)).toEqual([1, -1]);
  });

  it("用力一扫（惯性两秒多）只切一格，惯性尾巴里的抖动不算新的一下", () => {
    const s = swipe(0, 1, 80);
    const t = s[s.length - 1][0];
    const jitter: [number, number][] = [1, 2, 1, 2, 1, 1, 2, 1].map((d, i) => [t + 16 * (i + 1), d]);
    expect(run([...s, ...jitter], true)).toEqual([1]);
  });

  it("WebKit 忙时把几帧合成一个事件（增量相加、隔得也久），惯性里不会因此多切", () => {
    const s = swipe(0, 1, 40);
    // 惯性中段每 4 帧合成 1 个：增量是 4 帧之和，离上一个事件 64ms
    const merged: [number, number][] = [];
    s.forEach(([t, d], i) => (i > 20 && i < 60 && i % 4 !== 0 ? (merged[merged.length - 1] = [t, merged[merged.length - 1][1] + d]) : merged.push([t, d])));
    expect(run(merged, true)).toEqual([1]);
  });

  it("页面忙了一阵、积下的事件挤在一起处理（时间几乎相同），惯性里不会因此多切", () => {
    const s = swipe(0, 1, 60);
    // 每隔 200ms 忙 80ms：忙的时候到的事件，忙完后每隔 0.5ms 处理一个
    let lastT = -Infinity;
    const squeezed = s.map(([t, d]): [number, number] => {
      const busyEnd = Math.floor(t / 200) * 200 + 80;
      lastT = Math.max(t % 200 < 80 && t > 200 ? busyEnd : t, lastT + 0.5);
      return [lastT, d];
    });
    expect(run(squeezed, true)).toEqual([1]);
  });

  it("手指慢慢拖、速度时快时慢（没有惯性）只切一格", () => {
    const drag = [2, 4, 6, 5, 3, 4, 6, 7, 5, 4, 6, 8, 6, 5, 3, 2].map((d, i): [number, number] => [i * 16, d]);
    expect(run(drag, true)).toEqual([1]);
  });

  it("鼠标滚轮快速连转一阵（越转越快，间隔不到 200ms）只切一格，和以前一样", () => {
    expect(run([[0, 4], [60, 4], [110, 8], [150, 12], [185, 16], [215, 16]], true)).toEqual([1]);
  });
});

describe("wheelTime", () => {
  it("Mac 用事件自己的时间戳，取不到时用当前时间；Windows 照旧用当前时间", () => {
    expect(wheelTime({ timeStamp: 1234.5 }, true)).toBe(1234.5);
    expect(wheelTime({ timeStamp: 0 }, true)).not.toBe(0);
    expect(wheelTime({ timeStamp: 1234.5 }, false)).not.toBe(1234.5);
  });
});

describe("wheelStep (Windows, 保持原样)", () => {
  it("鼠标一格 100 像素切一格，220ms 内不重复切", () => {
    expect(run([[0, 100], [100, 100], [400, 100]], false)).toEqual([1, 1]);
  });

  it("累计不满 40 像素不切", () => {
    expect(run([[0, 10], [16, 10], [32, 10]], false)).toEqual([]);
  });
});
