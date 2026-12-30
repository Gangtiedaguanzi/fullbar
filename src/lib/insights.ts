import type { RateWindow, Tok } from "../types";

// CC Switch 的输入口径。各来源进入账本前已拆出缓存写入及读取，不能再扣一次。
export function cacheHit(t: Tok | null) {
  if (!t || ((t.cacheMissing ?? 0) & 1) || ![t.inp, t.cw, t.cr].every(n => Number.isSafeInteger(n) && n >= 0)) return null;
  const input = t.inp + t.cw + t.cr;
  if (!input) return null;
  const pct = 100 * t.cr / input;
  if (pct > 0 && pct < .1) return "<0.1%";
  if (pct > 99.9 && pct < 100) return ">99.9%";
  return Math.round(pct * 10) / 10 + "%";
}

const minute = 60_000;

// 改自 CodexBar UsagePace 的线性分支。以读数时刻计算本周期平均值，
// 不能让界面时钟将一条旧读数稀释成越来越低的速度。仅供展示，不更新剩余额度。
export function quotaPace(w: RateWindow, observed: number | null, now: number) {
  const { windowMinutes: minutes, resetsAtMs: end, usedPercent: used } = w;
  if (!observed || !minutes || !end || ![observed, minutes, end, used, now].every(Number.isFinite)
      || observed > now || now - observed > 15 * minute || end <= now
      || used < 0.5 || used >= 99.5 || minutes <= 0) return null;
  const elapsed = minutes * minute - (end - observed);
  if (elapsed < 15 * minute || elapsed < minutes * minute * .01) return null;
  const perHour = used * 60 * minute / elapsed;
  const emptyAt = observed + (100 - used) * elapsed / used;
  if (emptyAt <= now) return null;
  return { perHour, emptyAt: emptyAt < end ? emptyAt : null };
}
