import { describe, it, expect } from "vitest";
import { cacheHit, quotaPace } from "./insights";
import { mockAgy, mockSetup, mockSnapshots, mockTasks } from "./mock";
import { matchTask } from "../components/TasksPage";
import { headline, platformView, tokTotal, visibleSnapshots } from "./view";

const now = Date.UTC(2026, 4, 10, 10);
const hour = 3_600_000;
const slot = { windowMinutes: 300, resetsAtMs: now + 3 * hour, usedPercent: 50 };

describe("轻量用量指标", () => {
  it("分母只含输入、写入和读取，零输入和 0% 分开", () => {
    const t = { inp: 5, cw: 15, cr: 80, out: 990, rsn: 700 };
    expect(cacheHit(t)).toBe("80%");
    expect(cacheHit({ ...t, cr: 0 })).toBe("0%");
    expect(cacheHit({ ...t, inp: 0, cw: 0, cr: 0 })).toBeNull();
    expect(cacheHit(null)).toBeNull();
    expect(cacheHit({ ...t, cr: -1 })).toBeNull();
    expect(cacheHit({ ...t, inp: 99999999 })).toBe("<0.1%");
  });
  it("周期均速固定在实测时刻，重置更早则不预测耗尽", () => {
    const actual = { perHour: 25, emptyAt: now + 2 * hour };
    expect(quotaPace(slot, now, now)).toEqual(actual);
    expect(quotaPace(slot, now, now + 600000)).toEqual(actual);
    expect(quotaPace({ ...slot, usedPercent: 40 }, now, now)?.emptyAt).toBeNull();
    expect(quotaPace({ ...slot, usedPercent: 5 }, now, now)?.emptyAt).toBeNull();
  });
  it("缺乏有效窗口、刚重置、过旧、已耗尽和预测时间已过均不外推", () => {
    for (const t of [null, now - hour, now + 1]) expect(quotaPace(slot, t, now)).toBeNull();
    for (const usedPercent of [0, 100, NaN, Infinity]) expect(quotaPace({ ...slot, usedPercent }, now, now)).toBeNull();
    for (const resetsAtMs of [null, now, now + 5 * hour - 60000, now + 6 * hour]) {
      expect(quotaPace({ ...slot, resetsAtMs }, now, now)).toBeNull();
    }
    expect(quotaPace({ ...slot, usedPercent: 99 }, now, now + 600000)).toBeNull();
  });
  it("第三方容量不替换 Gemini 的主次窗口，跨天离线时各池均保留", () => {
    const a = mockAgy("normal", now);
    a.limits.reverse();
    expect(headline(platformView(a, now))?.remaining).toBe(19);
    expect(platformView(a, now).short?.remaining).toBe(93);
    const v = platformView({ ...a, quotaState: "not-running" }, now + 8 * 24 * hour);
    expect(v.primary?.remaining).toBe(19);
    expect(v.others.find(l => l.id.startsWith("agy_pool_") && l.windowMinutes === 300)?.remaining).toBe(12);
    for (const l of [v.primary!, ...v.others]) {
      expect(l.leftMs).toBeNull();
      expect(l.pace).toBeNull();
      expect(l.inferred).toBe(false);
    }
  });
  it("WorkBuddy 不继承老授权，支持单独隐藏与撤权", () => {
    const original = mockSetup().defaults;
    expect(original.workbuddy).toBe(false);
    const data = mockSnapshots(new URLSearchParams("workbuddy=normal"), now);
    const enabled = { ...original, workbuddy: true };
    expect(visibleSnapshots(data, [], original).workbuddy).toBeNull();
    expect(visibleSnapshots(data, ["workbuddy"], enabled).workbuddy).toBeNull();
    const v = platformView(visibleSnapshots(data, [], enabled).workbuddy!, now);
    expect(v.costUnknown).toBe(true);
    expect(v.primary).toBeNull();
    expect(v.d1?.cr).toBeGreaterThan(0);
  });
  it("六平台示例按模型筛选后，任务数和用量分别与集中验收一致", () => {
    const data = mockTasks(now, new URLSearchParams("grok=normal&workbuddy=normal"));
    const totals = (keyword: string) => {
      const rows = data.tasks.map(task => matchTask(task, keyword)).filter(t => t !== null);
      return [rows.length, rows.flatMap(t => t.models).reduce((sum, m) => sum + tokTotal(m.tok), 0)];
    };
    expect(totals("智谱")).toEqual([12, 9_667_203]);
    expect(totals("minimax")).toEqual([4, 1_528_165]);
  });
  it("模型查找不累计同一任务里的无关模型，不修改原始数据", () => {
    const t = mockTasks(now, new URLSearchParams("workbuddy=normal")).tasks.find(t => t.platform === "workbuddy" && t.models.length === 2)!;
    for (const word of ["智谱", "glm", "z.ai"]) expect(matchTask(t, word)?.models.map(m => m.model)).toEqual(["glm-5"]);
    expect(matchTask(t, "minimax")?.models.map(m => m.model)).toEqual(["MiniMax-M2"]);
    expect(matchTask(t, "workbuddy")?.models).toHaveLength(2);
    expect(matchTask(t, "unrelated")).toBeNull();
  });
});
