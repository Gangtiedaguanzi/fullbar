import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { Welcome } from "../components/Setup";
import { PlatformIcon } from "../components/PlatformIcon";
import { getCapsulePlatform } from "./bridge";
import { mockSetup, mockSnapshots, mockTasks } from "./mock";
import { EMPTY_SNAPSHOTS, PLATFORMS, PLATFORM_NAME, SOURCES } from "./platforms";

describe("平台登记表", () => {
  it("沿用已有 ID、顺序和授权键，每个平台都有图标", () => {
    expect(SOURCES).toEqual(["codex", "claude", "agy", "ds", "grok", "workbuddy", "zcode", "minimax"]);
    expect(SOURCES.map(id => PLATFORM_NAME[id])).toEqual(["Codex", "Claude Code", "Antigravity", "DeepSeek", "Grok Build", "WorkBuddy", "智谱 ZCode", "MiniMax Code"]);
    expect(SOURCES.map(id => PLATFORMS[id].quota)).toEqual(["codex", "claudeQuota", "agyQuota", "dsBalance", null, null, null, null]);
    expect(new Set(SOURCES.map(id => PLATFORMS[id].order)).size).toBe(SOURCES.length);
    for (const id of SOURCES) {
      const icon = renderToStaticMarkup(<PlatformIcon id={id} />);
      expect(icon).toContain("mask-image:");
      expect(icon).not.toContain("undefined");
    }
  });

  it("空快照、示例快照和任务覆盖同一组平台", () => {
    const mock = mockSnapshots();
    expect(Object.keys(EMPTY_SNAPSHOTS)).toEqual(SOURCES);
    expect(SOURCES.every(id => EMPTY_SNAPSHOTS[id] === null && mock[id]?.platform === id)).toBe(true);
    const tasks = mockTasks(Date.now(), new URLSearchParams("grok=normal&workbuddy=normal&zcode=normal&minimax=normal"));
    expect([...new Set(tasks.tasks.map(t => t.platform))]).toEqual(SOURCES);
    expect(Object.keys(tasks.since)).toEqual(SOURCES);
    expect(mockTasks(Date.now(), new URLSearchParams("state=missing&claude=noauth&agy=scan")).tasks.every(t => t.platform === "ds")).toBe(true);
  });

  it("欢迎页保留共用额度开关、Claude 命令行检测和 Harness 子开关", () => {
    const setup = mockSetup();
    setup.tools.grok = true;
    setup.tools.workbuddy = true;
    setup.tools.minimax = setup.tools.zcode = true;
    setup.tools.claude = false;
    setup.tools.claudeCli = true;
    setup.tools.dsHarnessKey = false;
    const page = renderToStaticMarkup(<Welcome setup={setup} />);
    expect(page).not.toContain("未安装");
    expect(page).toMatch(/aria-label="Codex 额度"[^>]*aria-disabled="true"/);
    expect(page).toContain('aria-checked="false" aria-label="使用 DeepSeek Harness 的 key"');
    for (const id of SOURCES) {
      expect(page).toContain(PLATFORM_NAME[id] + " 记录");
      expect(page.includes(PLATFORM_NAME[id] + " 额度")).toBe(!!PLATFORMS[id].quota);
    }
  });

  it("胶囊保留已有选择，旧值无效或存储不可用时回到首个平台", () => {
    try {
      for (const id of [...SOURCES, "overview", "unknown", null]) {
        vi.stubGlobal("localStorage", { getItem: () => id });
        expect(getCapsulePlatform()).toBe(SOURCES.find(p => p === id) ?? "codex");
      }
      vi.stubGlobal("localStorage", { getItem() { throw new Error("unavailable"); } });
      expect(getCapsulePlatform()).toBe("codex");
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
