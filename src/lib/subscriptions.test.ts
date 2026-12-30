import { describe, expect, it } from "vitest";
import { mockSetup, mockSnapshots } from "./mock";
import { example, withPlans } from "./subscriptions";
import { cacheHit } from "./insights";
import { connectedSources, headline, mergeSnapshots, overviewView, platformView, tokTotal, visibleSnapshots } from "./view";
import { SOURCES, mapSources } from "./platforms";

const now = Date.UTC(2026, 11, 20, 8);
const raw = mockSnapshots(new URLSearchParams("grok=normal&workbuddy=normal&zcode=normal&minimax=normal"), now);
const plans = { zcode: example("zcode", now), minimax: example("minimax", now) };
const grants = mapSources(() => true);
const all = { ...mockSetup().defaults, ...grants };
const local = visibleSnapshots(raw, [], all);
const withBoth = withPlans(local, raw, plans, [], now);

describe("本机 Agent 与独立订阅", () => {
  it("旧设置默认不读取，两个订阅都可在没有使用权限时单独展示", () => {
    const defaults = mockSetup().defaults;
    expect([defaults.zcode, defaults.minimax]).toEqual([false, false]);
    const disabled = visibleSnapshots(raw, [], defaults);
    expect(disabled.zcode).toBeNull();
    const linked = withPlans(disabled, raw, plans, [], now);
    for (const id of ["minimax", "zcode"] as const) {
      expect(linked[id]).toMatchObject({ balanceOnly: true, latestModel: null, days: [], cumulative: null, status: "missing" });
      expect(headline(platformView(linked[id]!, now))).not.toBeNull();
    }
    expect(mergeSnapshots(linked)).toEqual(mergeSnapshots(disabled));
  });
  it("只显示缺价平台时，空闲日和分项取整不能把近 30 天变成免费", () => {
    for (const wb of [false, true]) {
      const snaps = visibleSnapshots(raw, SOURCES.filter(id => id !== "zcode" && id !== "minimax" && !(wb && id === "workbuddy")), all);
      expect(overviewView(snaps, now)).toMatchObject({ cost30: null, costUnknown: true });
      for (const id of ["zcode", "minimax", "workbuddy"] as const) {
        for (const day of snaps[id]?.days ?? []) {
          if (day.tok && day.cost === null) expect(day.unpriced).toBe(tokTotal(day.tok));
        }
      }
    }
  });
  it("缺价量少报时按当天无价的实际用量汇总，保留真正已知的零成本", () => {
    const s = raw.zcode!;
    const tok = { inp: 100, cr: 0, cw: 0, out: 20, rsn: 0 };
    const day = { day: s.today, tok, cost: null, unpriced: 119 };
    const snaps = visibleSnapshots(raw, SOURCES.filter(id => id !== "zcode" && id !== "minimax"), all);
    snaps.zcode = { ...s, days: [day] };
    const zero = { ...day, cost: 0, unpriced: 0 };
    snaps.minimax = { ...raw.minimax!, days: [{ ...zero, tok: { ...tok, inp: 0, out: 0 } }] };
    expect(overviewView(snaps, now)).toMatchObject({ cost30: null, costUnknown: true });
    snaps.minimax.days = [zero];
    expect(overviewView(snaps, now)).toMatchObject({ cost30: 0, costUnknown: false, unpricedDays30: 1 });
  });
  it("两个周期取较低值，保留本地任务，汇总用量不翻倍", () => {
    expect(headline(platformView(withBoth.zcode!, now))?.remaining).toBe(48);
    expect(headline(platformView(withBoth.minimax!, now))?.remaining).toBe(81);
    expect(mergeSnapshots(withBoth)).toEqual(mergeSnapshots(local));
    expect(withBoth.zcode?.cumulative).toBe(local.zcode?.cumulative);
  });
  it("撤销一个连接立即恢复本机用量，隐藏另一个平台也不漏出旧快照", () => {
    const result = withPlans(visibleSnapshots(raw, ["minimax"], all), raw, { ...plans, zcode: null }, ["minimax"], now);
    expect(result.zcode?.limits).toHaveLength(0);
    expect(result.minimax).toBeNull();
    expect(result.zcode?.cumulative).toBeTruthy();
    expect(raw.zcode?.plan).toBeNull();
  });
  it("失效、到期和时间回退不推断满额，不生成预测", () => {
    for (const t of [now - 1, now + 900000]) {
      const v = platformView(withPlans(local, raw, plans, [], t).zcode!, t);
      expect(v.quotaState).toBe("waiting");
      expect(headline(v)).toBeNull();
    }
    const zcode = example("zcode", now);
    zcode.windows[0].resetMs = now;
    expect(headline(platformView(withPlans(local, raw, { zcode }, [], now).zcode!, now))?.remaining).toBe(63);
    zcode.windows[1].remaining = null;
    const unlimited = withPlans(local, raw, { zcode }, [], now);
    expect(unlimited.zcode).toMatchObject({ limits: [], unlimitedCredits: true });
  });
  it("八平台全部显示组合与订阅隐藏规则一致", () => {
    for (let mask = 0; mask < 2 ** SOURCES.length; mask++) {
      const hidden = SOURCES.filter((_, i) => !(mask & (1 << i)));
      const snaps = withPlans(visibleSnapshots(raw, hidden, all), raw, plans, hidden, now);
      expect(connectedSources(mapSources(id => snaps[id] ? platformView(snaps[id], now) : null))).toEqual(SOURCES.filter(id => !hidden.includes(id)));
    }
  });
  it("区分零命中、未报告、只缺写入和混合汇总", () => {
    const t = { inp: 100, cr: 0, cw: 0, out: 3, rsn: 0 };
    expect(cacheHit(t)).toBe("0%");
    expect(cacheHit({ ...t, cacheMissing: 1 })).toBeNull();
    expect(cacheHit({ ...t, cacheMissing: 2, cr: 100 })).toBe("50%");
    const s = raw.minimax!;
    const days = s.days.map((d, i) => i === s.days.length-1 ? { ...d, tok: { ...t, cacheMissing: 1 } } : d);
    const aggregate = platformView(mergeSnapshots({ ...raw, minimax: { ...s, days } })!, now);
    expect(cacheHit(aggregate.d30)).toBeNull();
    expect(cacheHit(aggregate.d1)).toBeNull();
  });
});
