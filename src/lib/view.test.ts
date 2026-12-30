import { describe, expect, it } from "vitest";
import { balanceLevel, CODEX_REFRESH_TIP, connectedSources, fromCodex, isConnected, levelWord, limitTag, mergeSnapshots, platformView, QUOTA_STATE_TIP, quotaStale, headline, readPct, stateLabel, windowView } from "./view";
import { AGY_STATES, CLAUDE_STATES, CODEX_STATES, DS_STATES, mockAgy, mockClaude, mockDs, mockSnapshot, mockSnapshots } from "./mock";
import { fPlan, fProgress, progressPct, tokStr } from "./format";
import { overviewView, visibleSnapshots } from "./view";

const NOW = new Date(2026, 0, 15, 15, 0).getTime();
const codexView = (s: Parameters<typeof mockSnapshot>[0]) => platformView(fromCodex(mockSnapshot(s, NOW), NOW), NOW);

describe("platformView", () => {
  it("把'未找到'和'零用量'分开", () => {
    const missing = codexView("missing");
    expect(missing.found).toBe(false);
    expect(missing.d1).toBeNull();
    expect(missing.d30).toBeNull();

    const zero = codexView("zero");
    expect(zero.found).toBe(true);
    expect(zero.d1).not.toBeNull();
    expect(zero.d30 && zero.d30.inp + zero.d30.cr + zero.d30.out).toBe(0);
    expect(zero.cost30).toBe(0);
    expect(zero.costUnknown).toBe(false);
  });

  it("刚启动、还没有账本：算读取中，不算没找到", () => {
    const v = codexView("start");
    expect(v.found).toBe(true);
    expect(v.scanning).toBe(true);
  });

  it("过了重置时间推断已重置、剩余 100%", () => {
    const v = windowView({ usedPercent: 71, windowMinutes: 10080, resetsAtMs: NOW - 1000 }, NOW)!;
    expect(v).toMatchObject({ remaining: 100, inferred: true });
    const w = windowView({ usedPercent: 38.4, windowMinutes: 10080, resetsAtMs: NOW + 3600_000 }, NOW)!;
    expect(w).toMatchObject({ remaining: 62, used: 38, inferred: false, leftMs: 3600_000 });
  });

  it("周窗口按长度认，不按 primary / secondary 位置认", () => {
    const v = codexView("fiveh");
    expect(v.primary?.windowMinutes).toBe(10080);
    expect(v.short?.windowMinutes).toBe(300);
    expect(v.others).toHaveLength(1);
  });

  it("缺价的日子单独计数", () => {
    const v = codexView("normal");
    expect(v.unpricedDays30).toBe(1);
    expect(v.costDays).toHaveLength(30);
  });

  it("Claude：大图是本周，5 小时可切换，按模型周限（接口给哪个显示哪个）放在其余行", () => {
    const v = platformView(mockClaude("normal", NOW), NOW);
    expect(v.primary?.id).toBe("seven_day");
    expect(v.short?.id).toBe("five_hour");
    expect(v.others.map(l => l.id)).toEqual(["five_hour", "seven_day_fable"]);
    // 令牌过期：照旧显示上次的额度；5 小时窗口过了重置时间按已重置算
    const ex = platformView(mockClaude("expired", NOW), NOW);
    expect(ex.primary?.remaining).toBe(54);
    expect(ex.short?.inferred).toBe(true);
    expect(ex.short?.remaining).toBe(100);
    expect(ex.quotaState).toBe("expired");
    expect(ex.found).toBe(true);
  });

  it("各档位：Codex Plus 能切 5 小时；Claude 最高档没有 5 小时；只有 5 小时的档位大图就是 5 小时", () => {
    const plus = codexView("plus");
    expect([plus.primary?.label, plus.short?.label, plus.plan]).toEqual(["本周", "5 小时", "plus"]);
    expect(codexView("pro20x").short).toBeNull();
    expect(codexView("enterprise").primary).toBeNull();
    const ultra = platformView(mockClaude("ultra", NOW), NOW);
    expect([ultra.primary?.id, ultra.short, ultra.others.map(l => l.label)]).toEqual(["seven_day", null, ["Fable 本周", "Opus 本周"]]);
    const session = platformView(mockClaude("session", NOW), NOW);
    expect([session.primary?.label, session.short, session.others.length]).toEqual(["5 小时", null, 0]);
    expect([platformView(mockAgy("free", NOW), NOW).primary?.label, platformView(mockAgy("free", NOW), NOW).short]).toEqual(["5 小时", null]);
    expect(platformView(mockDs("usd", NOW), NOW).balance?.currency).toBe("USD");
  });

  it("所有档位 / 状态组合都能算出视图和总览", () => {
    // 每种状态的快照只造一次（造示例数据比算视图慢得多），单个平台的视图各算一次，再拼出全部组合算总览
    const codex = CODEX_STATES.map(s => fromCodex(mockSnapshot(s, NOW), NOW));
    const claude = CLAUDE_STATES.map(s => mockClaude(s, NOW));
    const agy = AGY_STATES.map(s => mockAgy(s, NOW));
    const ds = DS_STATES.map(s => mockDs(s, NOW));
    for (const s of [...codex, ...claude, ...agy, ...ds]) {
      const v = platformView(s, NOW);
      if (v.primary) expect(v.primary.remaining).toBeGreaterThanOrEqual(0);
      if (v.short) expect(v.primary).not.toBeNull();
      if (v.primary) expect(headline(v)!.remaining).toBeLessThanOrEqual(v.primary.remaining);
    }
    for (const c of codex) for (const cl of claude) for (const a of agy) for (const d of ds) overviewView({ grok: null, workbuddy: null, zcode: null, minimax: null, codex: c, claude: cl, agy: a, ds: d }, NOW);
  });

  it("套餐名：认识的换正式写法，倍数保持 20x", () => {
    expect(["max 20x", "pro_20x", "prolite", "plus", "ultra", "team"].map(fPlan)).toEqual(["Max 20x", "Pro 20x", "Pro Lite", "Plus", "Ultra", "Team"]);
  });

  it("Antigravity：Gemini 组的本周是大图，5 小时放其余行、胶囊可切换", () => {
    const v = platformView(mockAgy("normal", NOW), NOW);
    expect(v.primary?.id).toBe("weekly");
    expect(v.primary?.remaining).toBe(19);
    expect(v.short?.id).toBe("five_hour");
    expect(v.others.map(l => l.label)).toEqual(["5 小时", "Claude/GPT 本周", "Claude/GPT 5 小时"]);
    expect(v.others[2].remaining).toBe(12);
    expect(platformView(mockAgy("unsupported", NOW), NOW).primary).toBeNull();
  });

  it("Antigravity 离线保留各窗口的实测值，跨重置时间也不推算 100%", () => {
    const snapshot = mockAgy("cached", NOW);
    for (const quotaState of ["waiting", "not-running", "unsupported", "error"] as const) {
      const v = platformView({ ...snapshot, quotaState }, NOW + 8 * 86_400_000);
      expect(quotaStale(v)).toBe(true);
      expect(v.quotaObservedMs).toBe(NOW - 86_400_000);
      expect(v.primary).toMatchObject({ remaining: 69, inferred: false, leftMs: null, resetsAtMs: null });
      expect(v.short).toMatchObject({ remaining: 88, inferred: false, leftMs: null, resetsAtMs: null });
      expect(headline(v)).toBe(v.primary);
    }
    const zero = platformView({ ...snapshot, limits: [{ ...snapshot.limits[1], usedPercent: 100 }] }, NOW);
    expect(headline(zero)?.remaining).toBe(0);
    const fresh = platformView(mockAgy("normal", NOW), NOW);
    expect(quotaStale(fresh)).toBe(false);
    expect(fresh.short?.leftMs).toBeGreaterThan(0);
  });

  it("Antigravity 没有可读日志时，已有额度仍可看，隐藏或关闭授权后不可看", () => {
    const agy = { ...mockAgy("cached", NOW), status: "missing" as const };
    const raw = { agy, codex: null, claude: null, ds: null, grok: null, workbuddy: null, zcode: null, minimax: null };
    const visible = visibleSnapshots(raw, []).agy;
    expect(visible).toBeTruthy();
    expect(isConnected(platformView(visible!, NOW))).toBe(true);
    expect(visibleSnapshots(raw, ["agy"]).agy).toBeNull();
    expect(visibleSnapshots(raw, [], null).agy).toBeNull();
    expect(visibleSnapshots({ ...raw, agy: { ...agy, limits: [] } }, []).agy).toBeNull();
    expect(visibleSnapshots({ ...raw, agy: { ...agy, quotaState: "off" } }, []).agy).toBeNull();
  });

  it("DeepSeek：没有额度、显示余额；价格全未知时记为未知，不当 0", () => {
    const s = mockDs("normal", NOW);
    const v = platformView(s, NOW);
    expect(v.balance?.amount).toBe(23.5);
    expect(v.primary).toBeNull();
    expect(v.costUnknown).toBe(false);
    const unknown = platformView({ ...s, days: s.days.map(d => (d.tok && d.cost ? { ...d, cost: null, unpriced: d.tok.inp + d.tok.cr + d.tok.out } : d)) }, NOW);
    expect(unknown.costUnknown).toBe(true);
    expect(unknown.cost30).toBeNull();
  });

  it("今日缺价、零用量与近 30 天的成本分别判断", () => {
    const s = fromCodex(mockSnapshot("normal", NOW));
    const [prev, today] = s.days.slice(-2);
    const used = { inp: 12, out: 0, cr: 0, cw: 0, rsn: 0 };
    const zero = { ...used, inp: 0 };
    const withUsage = { ...s, days: [
      { ...prev, tok: used, cost: 2, unpriced: 0 }, { ...today, tok: zero, cost: 0, unpriced: 0 },
    ] };
    const ds = { ...mockDs("normal", NOW), days: [{ ...today, tok: used, cost: null, unpriced: 12 }] };
    const sum = mergeSnapshots({ codex: withUsage, ds, grok: null, workbuddy: null, zcode: null, minimax: null, claude: null, agy: null })!;
    const v = platformView(sum, NOW);
    expect(v.cost30).toBe(2);
    expect(v.cost1).toBeNull();
    expect(v.costDays[1]).toMatchObject({ known: false, cost: null, unpriced: 12 });
    const prior = platformView({ ...s, days: [
      { ...prev, tok: used, cost: null, unpriced: 12 }, withUsage.days[1],
    ] }, NOW);
    expect(prior.costUnknown).toBe(true);
    expect(prior.cost1).toBe(0);
  });

  it("总览：按日期相加，只要有一个平台有记录就算有记录", () => {
    const codex = fromCodex(mockSnapshot("normal", NOW));
    const d0 = mockDs("normal", NOW);
    // 让 DeepSeek 整段没价：总览成本只加 Codex 的，缺价部分进 unpriced
    const ds = { ...d0, days: d0.days.map(d => (d.tok ? { ...d, cost: null } : d)) };
    const m = mergeSnapshots({ grok: null, workbuddy: null, zcode: null, minimax: null, codex, claude: null, agy: null, ds })!;
    const day = (s: typeof codex, k: string) => s.days.find(d => d.day === k)!;
    const k = codex.days[codex.days.length - 3].day;
    const a = day(codex, k).tok!, b = day(ds, k).tok!;
    expect(day(m, k).tok!.cr).toBe(a.cr + b.cr);
    expect(day(m, k).cost).toBeCloseTo(day(codex, k).cost!);
    const allMissing = mergeSnapshots({ grok: null, workbuddy: null, zcode: null, minimax: null, codex: fromCodex(mockSnapshot("missing", NOW)), claude: null, agy: null, ds: null });
    expect(allMissing).toBeNull();
  });
});

describe("Codex 额度记录太旧", () => {
  it("超过 12 小时没更新就标待刷新，数字照旧显示", () => {
    expect(codexView("normal").quotaState).toBe("ok");
    const old = codexView("reset");
    expect(old.quotaState).toBe("expired");
    expect(old.primary).toMatchObject({ remaining: 100, inferred: true });
    expect(stateLabel("codex", "expired")).toBe("待刷新");
  });
});

describe("修补：单位、状态词、已连接", () => {
  it("token 上万亿用万亿，千亿级不带小数", () => {
    expect(tokStr(1.33358e12)).toBe("1.33 万亿");
    expect(tokStr(4.0924e11)).toBe("4092 亿");
    expect(tokStr(1.428e10)).toBe("142.8 亿");
  });

  it("额度 0% 是用完", () => {
    expect(levelWord(0)).toBe("用完");
    expect(levelWord(9)).toBe("告急");
    expect(levelWord(62)).toBe("充足");
  });

  it("DeepSeek 余额：0 用完、低于 ¥5 偏低、够用不标", () => {
    expect(balanceLevel({ amount: 0, currency: "CNY", granted: 0, toppedUp: 0 })?.word).toBe("用完");
    expect(balanceLevel({ amount: 0.42, currency: "CNY", granted: 0, toppedUp: 0.42 })?.level).toBe("low");
    expect(balanceLevel({ amount: 23.5, currency: "CNY", granted: 0, toppedUp: 23.5 })).toBeNull();
    expect(balanceLevel({ amount: 3.2, currency: "USD", granted: 3.2, toppedUp: 0 })).toBeNull();
  });

  it("没装、没授权、未返回快照的平台都不占位", () => {
    const pv = (s: Parameters<typeof platformView>[0]) => platformView(s, NOW);
    const views = { grok: null, workbuddy: null, zcode: null, minimax: null, codex: codexView("normal"), claude: pv(mockClaude("normal", NOW)), agy: pv(mockAgy("missing", NOW)), ds: pv(mockDs("noauth", NOW)) };
    expect(connectedSources(views)).toEqual(["codex", "claude"]);
    // DeepSeek 没有本机记录但设了 key：算已连接
    expect(isConnected({ ...pv(mockDs("missing", NOW)), keySaved: true })).toBe(true);
    const none = { grok: null, workbuddy: null, zcode: null, minimax: null, codex: codexView("missing"), claude: pv(mockClaude("missing", NOW)), agy: pv(mockAgy("missing", NOW)), ds: pv(mockDs("missing", NOW)) };
    expect(connectedSources(none)).toEqual([]);
    expect(isConnected(null)).toBe(false);
  });
});

describe("修补：最紧窗口、旧数据", () => {
  it("总览卡和胶囊看同一个额度：本周和 5 小时里剩得少的，按模型的周额度不算", () => {
    const v = platformView(mockClaude("max5x", NOW), NOW);
    const t = headline(v)!;
    expect(t.label).not.toBe("Fable 本周");
    expect(t).toBe(v.short && v.short.remaining < v.primary!.remaining ? v.short : v.primary);
    const plus = codexView("plus");
    expect(limitTag(headline(plus)!)).toBe("5h");
    const pro = codexView("normal");
    expect(headline(pro)).toBe(pro.primary);
  });

  it("待刷新、暂时取不到算旧数据；未登录、正常不算", () => {
    expect(quotaStale(codexView("stale"))).toBe(true);
    expect(quotaStale(platformView(mockClaude("expired", NOW), NOW))).toBe(true);
    expect(quotaStale(platformView(mockClaude("error", NOW), NOW))).toBe(true);
    expect(quotaStale(platformView(mockClaude("login", NOW), NOW))).toBe(false);
    expect(quotaStale(codexView("plus"))).toBe(false);
  });
});

describe("首次读取进度", () => {
  it("按 已读 / 总量 算百分比，向下取整，读完之前最多 99", () => {
    expect(progressPct([1603, 3818])).toBe(41);
    expect(progressPct([37, 214])).toBe(17);
    expect(progressPct([0, 214])).toBe(0);
    expect(progressPct([3818, 3818])).toBe(99);
    expect(progressPct([5000, 3818])).toBe(99);
    expect(progressPct([-3, 10])).toBe(0);
  });

  it("没有可用的量时不给百分比，只说正在读取", () => {
    expect(progressPct(null)).toBeNull();
    expect(progressPct(undefined)).toBeNull();
    expect(progressPct([0, 0])).toBeNull();
    expect(progressPct([Number.NaN, 10])).toBeNull();
    expect(fProgress(null)).toBe("正在读取");
    expect(fProgress([0, 0])).toBe("正在读取");
    expect(fProgress([1603, 3818])).toBe("正在读取 41%");
  });

  it("只在读取中才有进度；Antigravity、DeepSeek 后台不给进度", () => {
    expect(readPct({ scanning: true, progress: [42, 100] })).toBe(42);
    expect(readPct({ scanning: false, progress: [42, 100] })).toBeNull();
    expect(readPct(codexView("scan"))).toBe(17);
    expect(readPct(codexView("start"))).toBeNull();
    expect(readPct(codexView("normal"))).toBeNull();
    expect(readPct(platformView(mockClaude("scan", NOW), NOW))).toBe(4);
    expect(readPct(platformView(mockAgy("scan", NOW), NOW))).toBeNull();
    expect(readPct(platformView(mockDs("scan", NOW), NOW))).toBeNull();
  });

  it("Claude 全量补读：额度照常、近几天先出数、带进度；read= 能改进度", () => {
    const v = platformView(mockClaude("backfill", NOW), NOW);
    expect(v.scanning).toBe(true);
    expect(v.primary?.remaining).toBe(54);
    expect(v.d1).not.toBeNull();
    expect(readPct(v)).toBe(41);
    const s = mockSnapshots(new URLSearchParams("claude=backfill&state=scan&agy=scan&read=73"), NOW);
    expect(progressPct(s.claude!.progress)).toBe(73);
    expect(progressPct(s.codex!.progress)).toBe(73);
    expect(s.agy!.progress).toBeNull();
  });
});

describe("Codex 待刷新的提示", () => {
  it("说清楚只有这台电脑上用 Codex 才刷新，云端、网页、别的电脑用的看不到；Claude 的不变", () => {
    const tip = QUOTA_STATE_TIP.codex?.expired ?? "";
    expect(tip).toContain("在这台电脑上用一次 Codex");
    expect(tip).toContain("云端任务");
    expect(tip).toContain("别的电脑");
    expect(CODEX_REFRESH_TIP).not.toMatch(/^用一次/);
    expect(QUOTA_STATE_TIP.claude?.expired).toBe("登录令牌已过期\n用一次 Claude Code 就会刷新");
    expect(stateLabel("codex", "expired")).toBe("待刷新");
  });
});
