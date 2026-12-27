// @vitest-environment jsdom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "../App";
import { getSetup, getSnapshots, setPlatformVisible, saveConsent } from "./bridge";
import { SettingsPage, Welcome } from "../components/Setup";
import { PlatformPage } from "../components/PlatformPage";
import { OverviewPage } from "../components/OverviewPage";
import { Capsule } from "../components/Capsule";
import { mockDs, mockSetup, mockSnapshots } from "./mock";
import { mapSources, PLATFORM_NAME, SOURCES } from "./platforms";
import { mergeSnapshots, platformView, visibleSnapshots } from "./view";

const wait = (ms = 10) => new Promise(resolve => setTimeout(resolve, ms));
const current = (selector: string) => document.querySelector<HTMLElement>(selector);
const button = (label: string) => current(`button[aria-label="${label}"]`)!;
const tabs = () => Array.from(document.querySelectorAll<HTMLElement>("[data-tab]"), el => el.dataset.tab);
const click = async (target: HTMLElement) => {
  expect(target).toBeTruthy();
  await act(async () => { target.click(); await wait(); });
  await act(async () => { await wait(); });
};

describe("显示和授权独立", () => {
  let root: ReturnType<typeof createRoot>;
  beforeEach(async () => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
    window.__UC_Q = "tab=codex&still=1";
    localStorage.clear();
    for (const id of SOURCES) await setPlatformVisible(id, true);
    await saveConsent((await getSetup()).defaults);
    document.body.innerHTML = '<div id="root"></div>';
    root = createRoot(current("#root")!);
    await act(async () => root.render(<App />));
    await act(async () => { await wait(); });
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    delete window.__UC_Q;
    vi.unstubAllGlobals();
  });

  it("DeepSeek 只标记零值填充，充值和赠送互换、清零和刷新后仍按比例显示", async () => {
    const now = Date.now();
    const show = async (state: "normal" | "usd" | "empty") => {
      const v = platformView(mockDs(state, now), now);
      await act(async () => root.render(<PlatformPage v={v} />));
      return Array.from(document.querySelectorAll<HTMLElement>(".lims.bal .bar i"),
        el => [Number(el.style.getPropertyValue("--p")), el.hasAttribute("data-empty")]);
    };
    expect(await show("normal")).toEqual([[100, false], [0, true]]);
    expect(await show("usd")).toEqual([[0, true], [100, false]]);
    expect(await show("empty")).toEqual([[0, true], [0, true]]);
    expect(await show("normal")).toEqual([[100, false], [0, true]]);
  });

  it("搜索提示随面板移出和无指针换页消失", async () => {
    await click(button("任务"));
    const search = current(".t-search")!;
    const hover = () => search.dispatchEvent(new MouseEvent("pointermove", { bubbles: true }));
    hover();
    expect(current(".tip.show")?.textContent).toContain("按项目");
    current(".panel-shell")!.dispatchEvent(new Event("pointerleave"));
    expect(current(".tip.show")).toBeNull();
    hover();
    expect(current(".tip.show")).toBeTruthy();
    await click(button("设置"));
    expect(current(".tip.show")).toBeNull();
    await click(button("Antigravity"));
    expect(current(".tip.show")).toBeNull();
  });

  it("隐藏的提示不进入辅助功能树，再次悬停可恢复", async () => {
    const tip = current('[role="tooltip"]')!;
    expect(tip.getAttribute("aria-hidden")).toBe("true");
    await click(button("任务"));
    const search = current(".t-search")!;
    const hover = () => search.dispatchEvent(new MouseEvent("pointermove", { bubbles: true }));
    hover();
    expect(tip.textContent).toContain("按项目");
    expect(tip.hasAttribute("aria-hidden")).toBe(false);
    current(".panel-shell")!.dispatchEvent(new Event("pointerleave"));
    expect(tip.getAttribute("aria-hidden")).toBe("true");
    hover();
    expect(tip.hasAttribute("aria-hidden")).toBe(false);
    window.dispatchEvent(new Event("blur"));
    expect(tip.getAttribute("aria-hidden")).toBe("true");
    hover();
    await click(button("设置"));
    expect(tip.getAttribute("aria-hidden")).toBe("true");
    await click(button("Antigravity"));
    expect(tip.getAttribute("aria-hidden")).toBe("true");
  });

  it("单个提示目标卸载或窗口丢失指针时立即清理", async () => {
    const el = document.createElement("button");
    el.dataset.tip = "提示";
    document.body.append(el);
    const hover = () => el.dispatchEvent(new MouseEvent("pointermove", { bubbles: true }));
    hover();
    expect(current(".tip.show")).toBeTruthy();
    el.dispatchEvent(new MouseEvent("pointerout", { bubbles: true, relatedTarget: null }));
    expect(current(".tip.show")).toBeNull();
    hover();
    expect(current(".tip.show")).toBeTruthy();
    el.remove();
    await Promise.resolve();
    expect(current(".tip.show")).toBeNull();
  });

  it("隐藏当前平台后切到下一项，原始授权和账本不变，恢复后立即可见", async () => {
    const consent = (await getSetup()).consent;
    await click(button("设置"));
    await click(button("Codex 显示"));
    expect(button("Codex 记录").getAttribute("aria-checked")).toBe("true");
    expect((await getSetup()).consent).toEqual(consent);
    await click(button("设置"));
    expect(tabs()).toEqual(["overview", "tasks", "claude", "agy", "ds"]);
    expect(current(".capsule")?.dataset.platform).toBe("claude");
    expect(current(".page:not(.leave)")?.dataset.platform).toBe("claude");
    await click(button("总览"));
    expect(current(".pc[data-platform=codex]")).toBeNull();
    expect(document.querySelectorAll(".pc")).toHaveLength(3);
    await click(button("设置"));
    await click(button("Codex 显示"));
    await click(button("设置"));
    expect(current(".pc[data-platform=codex]")).toBeTruthy();
  });

  it("旧任务筛选回到全部，单平台和全隐藏时均可恢复", async () => {
    await click(button("任务"));
    await click(current('.pf button[aria-label="Codex"]')!);
    expect(current(".tasks-stats .v")?.textContent).toBe("22");
    await click(button("设置"));
    for (const id of SOURCES.slice(0, 3)) await click(button(PLATFORM_NAME[id] + " 显示"));
    await click(button("设置"));
    expect(tabs()).toEqual(["tasks", "ds"]);
    expect(current(".tasks-stats .v")?.textContent).toBe("7");
    expect(current(".pf")).toBeNull();
    expect(current(".tasks")?.textContent).not.toContain("Codex");
    await click(button("设置"));
    await click(button("DeepSeek 显示"));
    await click(button("设置"));
    expect(tabs()).toEqual(["overview"]);
    expect(current(".capsule")?.dataset.platform).toBe("overview");
    expect(current(".capsule")?.textContent).toContain("选择平台");
    expect(current(".tasks")).toBeNull();
    await click(current(".empty-state button")!);
    await click(button("Antigravity 显示"));
    await click(button("设置"));
    expect(tabs()).toEqual(["tasks", "agy"]);
    expect(current(".capsule")?.dataset.platform).toBe("agy");
  });

  it("显示开关不恢复已撤销的权限，点开额度不改变用量授权", async () => {
    await click(button("设置"));
    await click(button("Claude Code 记录"));
    await click(button("Claude Code 显示"));
    await click(button("Claude Code 显示"));
    expect((await getSetup()).consent?.claude).toBe(false);
    expect((await getSetup()).consent?.claudeQuota).toBe(true);
    await click(button("Claude Code 额度"));
    await click(button("设置"));
    expect(tabs()).not.toContain("claude");
  });

  it("确认新工具只列出待确认行，初始关着，暂不开启不会授权", async () => {
    window.__UC_Q = "new=agy&still=1";
    const setup = mockSetup();
    await act(async () => root.render(<Welcome setup={setup} review />));
    expect(button("Antigravity 记录").getAttribute("aria-checked")).toBe("false");
    expect(button("Antigravity 额度").getAttribute("aria-checked")).toBe("false");
    expect(button("Codex 记录")).toBeNull();
    await click(button("Antigravity 记录"));
    await click(current(".welcome .pill-btn")!);
    expect((await getSetup()).consent).toEqual(setup.consent);
  });

  it("关闭 DeepSeek 余额后只显示本地用量，不再展示或编辑密钥", async () => {
    const grants = { ...mockSetup().defaults, ds: true, dsBalance: false };
    const snap = visibleSnapshots(mockSnapshots(), [], grants).ds!;
    await act(async () => root.render(<PlatformPage v={platformView(snap, Date.now())} />));
    expect(current(".big .lvl")?.textContent).toBe("未开启");
    expect(current(".act")).not.toBeNull();
    expect(current("input[type=password]")).toBeNull();
    expect(document.body.textContent).not.toContain("API key");
  });

  it("未安装 Harness 仍能单独开启余额，不附带活跃任务或用量", async () => {
    window.__UC_Q = "tools=some&still=1";
    const setup = mockSetup();
    await act(async () => root.render(<SettingsPage setup={setup} hidden={[]} />));
    expect(button("DeepSeek 记录").getAttribute("aria-disabled")).toBe("true");
    expect(button("DeepSeek 额度").hasAttribute("aria-disabled")).toBe(false);
    expect(button("使用 DeepSeek Harness 的 key")).toBeNull();
    const c = { ...setup.consent!, dsBalance: true };
    const ds = visibleSnapshots(mockSnapshots(), [], c).ds;
    expect(ds).toMatchObject({ days: [], cumulative: null, latestModel: null, balanceOnly: true });
  });

  it("浏览器预览重新开启记录时显示样本，额度保持关闭", async () => {
    window.__UC_Q = "claude=noauth";
    const initial = mockSetup().consent!;
    const raw = await getSnapshots();
    expect(visibleSnapshots(raw, [], initial).claude).toBeNull();
    const shown = visibleSnapshots(raw, [], { ...initial, claude: true });
    expect(shown.claude?.days.length).toBeGreaterThan(0);
    expect(shown.claude?.quotaState).toBe("off");
  });

  it("Grok 初始关闭且没有额度开关，授权后只展示用量", async () => {
    window.__UC_Q = "new=grok&still=1";
    const setup = mockSetup();
    expect(setup.pendingPlatforms).toEqual(["grok"]);
    expect(setup.defaults.grok).toBe(false);
    await act(async () => root.render(<Welcome setup={setup} review />));
    expect(button("Grok Build 记录").getAttribute("aria-checked")).toBe("false");
    expect(button("Grok Build 额度")).toBeNull();
    expect(current(".cl-h")?.textContent).toBe("记录");
    await click(button("Grok Build 记录"));
    await click(current(".welcome .cta")!);
    const c = (await getSetup()).consent!;
    expect(c.grok).toBe(true);
    const raw = mockSnapshots();
    expect(visibleSnapshots(raw, ["grok"], c).grok).toBeNull();
    await act(async () => root.render(<PlatformPage v={platformView(raw.grok!, Date.now())} />));
    expect(current(".qcol")?.textContent).toContain("近 7 天用量");
    expect(current(".qcol")?.textContent).not.toContain("%");
    await act(async () => root.render(<SettingsPage setup={setup} hidden={[]} />));
    expect(current(".cl-row.sub")?.previousElementSibling?.textContent).toContain("DeepSeek");
  });

  it("五平台快切只更新主卡，余额和用量不画百分比，点主卡进入详情", async () => {
    const now = Date.now();
    const raw = mockSnapshots(new URLSearchParams("grok=normal"), now);
    const views = mapSources(id => platformView(raw[id]!, now));
    const days = views.grok.days.slice(-30);
    days[0] = { ...days[0], tok: null };
    days[1] = { ...days[1], tok: { inp: 0, cw: 0, cr: 0, out: 0, rsn: 0 } };
    views.grok.days = days;
    const open = vi.fn(), focus = vi.fn();
    const show = async (id: "codex" | "ds" | "grok") => {
      await act(async () => root.render(<OverviewPage all={null} views={views} focus={id} onFocus={focus} onOpen={open} />));
    };
    await show("codex");
    expect(document.querySelectorAll(".overview-switch button")).toHaveLength(5);
    expect(current(".spotlight .arc")).toBeTruthy();
    expect(current(".overview-number")?.textContent).toBe("62%");
    await click(current(".pc[data-platform=ds]")!);
    expect(focus).toHaveBeenCalledWith("ds");
    expect(open).not.toHaveBeenCalled();
    await show("ds");
    expect(current(".overview-number")?.textContent).toBe("¥23.50");
    expect(current(".spotlight .trk")).toBeNull();
    await show("grok");
    expect(current(".pc[aria-pressed=true]")?.dataset.platform).toBe("grok");
    expect(current(".overview-number small")?.textContent).toBe("万");
    expect(current(".spotlight .trk")).toBeNull();
    const bars = document.querySelectorAll(".mini-usage > span");
    expect(bars).toHaveLength(30);
    expect(bars[0].children).toHaveLength(0);
    expect(bars[1].querySelector("i")?.style.height).toBe("1px");
    await click(current(".spotlight")!);
    expect(open).toHaveBeenCalledWith("grok");
  });

  it("总览焦点在换页后保留，快切不切换胶囊，隐藏焦点后回退到可见平台", async () => {
    await click(button("总览"));
    const total = current(".cost")?.textContent;
    const cap = current(".capsule")?.dataset.platform;
    const select = (id: string) => current(`.overview-switch [data-platform=${id}]`)!;
    await click(select("claude"));
    expect(current(".spotlight")?.dataset.focus).toBe("claude");
    expect(current(".cost")?.textContent).toBe(total);
    expect(current(".capsule")?.dataset.platform).toBe(cap);
    await act(async () => { select("claude").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true })); });
    expect(current(".spotlight")?.dataset.focus).toBe("codex");
    expect(document.activeElement).toBe(select("codex"));
    await act(async () => { select("codex").dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true })); });
    expect(current(".spotlight")?.dataset.focus).toBe("ds");
    await click(current(".spotlight")!);
    expect(current(".page:not(.leave)")?.dataset.platform).toBe("ds");
    expect(current(".capsule")?.dataset.platform).toBe("ds");
    await click(button("总览"));
    expect(current(".spotlight")?.dataset.focus).toBe("ds");
    await click(button("设置"));
    await click(button("DeepSeek 显示"));
    await click(button("设置"));
    expect(current(".spotlight")?.dataset.focus).toBe("codex");
    expect(select("ds")).toBeNull();
  });

  it("首次读取与读完无额度分开，0% 留空轨道，过期读数不报重置时间", async () => {
    const show = async (state: string) => {
      const now = Date.now();
      const raw = mockSnapshots(new URLSearchParams({ state }), now);
      const views = mapSources(id => raw[id] ? platformView(raw[id]!, now) : null);
      await act(async () => root.render(<OverviewPage all={null} views={views} focus="codex" onFocus={vi.fn()} onOpen={vi.fn()} />));
    };
    await show("start");
    expect(current(".overview-number")?.textContent).toBe("读取中");
    await show("scan");
    expect(current(".overview-reading .overview-meta")?.textContent).toBe("17%");
    expect(current(".overview-trend .n")?.textContent).toBe("读取中");
    await show("enterprise");
    expect(current(".overview-number")?.textContent).toBe("暂无额度");
    expect(current(".pc[aria-pressed=true]")?.textContent).toBe("暂无额度");
    expect(current(".spotlight .trk")).toBeNull();
    await show("out");
    expect(current(".overview-number")?.textContent).toBe("0%");
    expect(current(".spotlight .trk")).toBeTruthy();
    expect(current(".spotlight .arc")).toBeNull();
    expect(current(".overview-reading .overview-meta")?.textContent).toContain("用完");
    await show("stale");
    expect(current(".spotlight .ring")?.dataset.stale).toBe("true");
    expect(current(".overview-reading .overview-meta")?.textContent).toBe("待刷新");
    expect(current(".pc[aria-pressed=true]")?.dataset.tip).toContain("待刷新");
    await show("normal");
    expect(current(".overview-number")?.textContent).toBe("62%");
    expect(current(".pc[aria-pressed=true]")?.textContent).toBe("62%");
    expect(current(".overview-reading .overview-meta")?.textContent).toContain("重置");
  });

  it("反重力的历史额度不触发低额度提醒、不进菜单栏，授权和新快照即时生效", async () => {
    const now = Date.now();
    const raw = mockSnapshots(new URLSearchParams("agy=cached"), now);
    const grants = { ...mockSetup().defaults, agy: true, agyQuota: true };
    const disabled = { ...grants, agyQuota: false };
    expect(visibleSnapshots(raw, [], disabled).agy).toMatchObject({ limits: [], quotaObservedMs: null, plan: null });
    const agy = { ...raw.agy!, status: "missing" as const };
    expect(visibleSnapshots({ ...raw, agy }, [], disabled).agy).toBeNull();
    expect(visibleSnapshots({ ...raw, agy }, [], { ...grants, agy: false }).agy).toBeNull();
    const percent = vi.fn();
    const show = async (s: NonNullable<typeof raw.agy>) => {
      const v = platformView(s, now);
      await act(async () => root.render(<>
        <Capsule view={v} platform="agy" pinned folded={false} onPercent={percent} />
        <PlatformPage v={v} />
      </>));
    };
    await show(agy);
    expect(current(".cap-pct")?.textContent).toBe("69%");
    expect(current(".cap-sub")?.textContent).toBe("未同步");
    expect(current(".big .lvl")?.dataset.tip).toContain("上次读取");
    expect(current(".lim .lv")?.textContent).toBe("88%");
    expect(current(".lim .lt")?.textContent).toBe("");
    expect(percent).toHaveBeenLastCalledWith(null);
    await show({ ...agy, limits: [{ ...agy.limits[0], usedPercent: 100 }] });
    expect(current(".cap-pct")?.textContent).toBe("0%");
    expect(current(".ring.flash")).toBeNull();
    await show(mockSnapshots(new URLSearchParams("agy=normal"), now).agy!);
    expect(current(".cap-sub")?.textContent).toContain("后重置");
    expect(percent).toHaveBeenLastCalledWith(19);
    const live = mockSnapshots(new URLSearchParams("agy=normal"), now).agy!;
    const main = { ...live.limits[0], label: "Gemini 3 Pro", resetsAtMs: null };
    await show({ ...live, limits: [main, { ...main, id: "agy_pool_other", label: "Claude/GPT" }] });
    expect(current(".cap-sub")?.textContent).toBe("重置时间未知");
    expect(current(".q-row .label")?.textContent).toBe("Gemini 3 Pro剩余");
  });

  it("套餐卡随新快照更新，过旧的 Codex 套餐仅在提示中出现", async () => {
    const show = async (query: string, id: "codex" | "claude") => {
      const snap = mockSnapshots(new URLSearchParams(query))[id]!;
      await act(async () => root.render(<PlatformPage v={platformView(snap, Date.now())} />));
      return current(".acct .plan")!.textContent;
    };
    expect(await show("state=plus", "codex")).toBe("Plus");
    expect(await show("state=normal", "codex")).toBe("Pro");
    expect(await show("state=stale", "codex")).toBe("待刷新");
    expect(current(".acct .plan")!.dataset.tip).toContain("上次记录为");
    expect(await show("claude=max5x", "claude")).toBe("Max 5x");
    expect(await show("claude=pro", "claude")).toBe("Pro");
    expect(await show("claude=login", "claude")).toBe("—");
  });

  it("套餐已变但额度尚未重查时，提示等待，不误报令牌过期", async () => {
    const snap = mockSnapshots(new URLSearchParams("claude=pro")).claude!;
    const v = platformView({ ...snap, quotaState: "waiting", limits: [], quotaObservedMs: null }, Date.now());
    await act(async () => root.render(<PlatformPage v={v} />));
    expect(current(".acct .plan")!.textContent).toBe("Pro");
    const status = current(".qcol .big .st")!;
    expect(status.textContent).toBe("待刷新");
    expect(status.dataset.tip).toContain("等待下次查询额度");
    expect(status.dataset.tip).not.toContain("令牌已过期");
  });

  it("Mac 隐藏胶囊前后都提示菜单栏和访达两个入口", async () => {
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 (Macintosh)" });
    await click(button("设置"));
    const tip = button("桌面胶囊").dataset.tip;
    const recovery = () => button("桌面胶囊").closest(".cl-row")!.textContent;
    expect(recovery()).toContain("访达重开 FullBar");
    expect(tip).toMatch(/菜单栏.*\n.*访达.*FullBar/);
    expect(button("桌面胶囊").getAttribute("aria-description")).toBe(tip);
    await click(button("桌面胶囊"));
    expect(current(".demo-cap")).toBeNull();
    expect(recovery()).toContain("访达重开 FullBar");
    await click(button("菜单栏百分比"));
    expect(button("桌面胶囊").dataset.tip).toBe(tip);
    await click(button("菜单栏百分比"));
    await click(button("桌面胶囊"));
  });

  it("两个图钉互不影响，关闭胶囊后能通过托盘恢复面板", async () => {
    vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 (Windows NT 10.0)" });
    expect(button("固定面板").getAttribute("aria-pressed")).toBe("false");
    expect(button("胶囊置顶").getAttribute("aria-pressed")).toBe("true");
    await click(button("固定面板"));
    await click(button("胶囊置顶"));
    expect(button("固定面板").getAttribute("aria-pressed")).toBe("true");
    expect(button("胶囊置顶").getAttribute("aria-pressed")).toBe("false");
    await click(button("设置"));
    expect(current("[aria-label=面板自动收起] [aria-pressed=true]")?.textContent).toBe("1 分钟");
    expect(button("桌面胶囊").dataset.tip).toContain("系统托盘");
    expect(button("桌面胶囊").dataset.tip).not.toContain("访达");
    expect(button("桌面胶囊").closest(".cl-row")!.textContent).not.toContain("访达");
    await click(button("桌面胶囊"));
    expect(current(".demo-cap")).toBeNull();
    await click(button("收起"));
    await act(async () => { await wait(245); });
    expect(current(".panel")).toBeNull();
    await click(button("打开或收起面板"));
    await act(async () => { await wait(60); });
    expect(button("固定面板").getAttribute("aria-pressed")).toBe("true");
    await click(button("设置"));
    await click(button("桌面胶囊"));
    await click(button("固定面板"));
    expect(button("胶囊置顶").getAttribute("aria-pressed")).toBe("false");
  });

  it("隐藏期间的新快照不参与总览，恢复后包含新增用量", () => {
    const raw = mockSnapshots();
    const only = SOURCES.filter(id => id !== "codex");
    const before = mergeSnapshots(visibleSnapshots(raw, only))!.cumulative!.tok.inp;
    const shown = mergeSnapshots(visibleSnapshots(raw, ["codex"]))!.cumulative!.tok.inp;
    raw.codex!.cumulative!.tok.inp += 123;
    expect(mergeSnapshots(visibleSnapshots(raw, ["codex"]))!.cumulative!.tok.inp).toBe(shown);
    expect(mergeSnapshots(visibleSnapshots(raw, only))!.cumulative!.tok.inp).toBe(before + 123);
    expect(mergeSnapshots(visibleSnapshots(raw, SOURCES))).toBeNull();
  });
});
