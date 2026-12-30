// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { PlanUsage } from "./PlanUsage";
import { example, PlanReadings } from "../lib/subscriptions";
import { renderToStaticMarkup } from "react-dom/server";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const rpc = vi.mocked(invoke);
const button = (name: string) => [...document.querySelectorAll("button")].find(b => b.getAttribute("aria-label") === name || b.textContent === name)!;
const click = async (name: string) => { await act(async () => { button(name).click(); }); };
const input = () => document.querySelector<HTMLInputElement>('input[type="password"]');
const value = "only-a-test-value";

describe("用户主动查询国内订阅", () => {
  let root: Root;
  const show = async (open = true) => act(async () => root.render(<PlanUsage open={open} />));
  beforeEach(() => {
    document.body.innerHTML = '<div id="root"></div>';
    root = createRoot(document.getElementById("root")!);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    vi.stubGlobal("__TAURI_INTERNALS__", {});
    rpc.mockReset().mockResolvedValue(null);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    vi.unstubAllGlobals();
    delete window.__UC_Q;
  });

  it("已有订阅读数时首帧和挂载后按钮一致，不再重新查询", async () => {
    const plans = { zcode: example("zcode"), minimax: example("minimax") };
    const page = <PlanReadings value={plans}><PlanUsage open /></PlanReadings>;
    const first = renderToStaticMarkup(page);
    expect(first).toContain("48%");
    expect(first).toContain("92%");
    expect(first).not.toContain("查询");
    await act(async () => root.render(page));
    expect(document.querySelectorAll(".mini-btn")).toHaveLength(4);
    expect(button("MiniMax 刷新").disabled).toBe(false);
    expect(rpc).not.toHaveBeenCalled();
    // 切回设置后才收到上次断开的通知，不应继续显示旧读数。
    await act(async () => root.render(<PlanReadings value={{ ...plans, zcode: null }}><PlanUsage open /></PlanReadings>));
    expect(button("智谱 GLM 查询")).toBeTruthy();
    expect(document.body.textContent).not.toContain("48%");
    expect(document.body.textContent).toContain("92%");
  });

  it("原生 QA 只出示例，没有密码框，也不调用真实命令", async () => {
    window.__UC_Q = "sample=1";
    await show();
    await click("MiniMax 查询");
    expect(input()).toBeNull();
    await click("查看示例");
    expect(document.body.textContent).toContain("92%");
    await click("MiniMax 断开");
    expect(document.body.textContent).not.toContain("92%");
    expect(rpc).not.toHaveBeenCalled();
  });

  it("打开设置只读进程状态，关面板清空尚未提交的输入", async () => {
    await show();
    await click("智谱 GLM 查询");
    expect(document.body.textContent).toContain("open.bigmodel.cn");
    input()!.value = value;
    await show(false);
    expect(input()).toBeNull();
    await show();
    await click("智谱 GLM 查询");
    expect(input()!.value).toBe("");
    for (const [cmd, args] of rpc.mock.calls) {
      expect(cmd).toBe("plan_usage");
      expect(args).toMatchObject({ action: "inspect", key: null });
    }
  });

  it("刷新期间重进设置，限流后仍能断开，不重试网络", async () => {
    const reading = { observedMs: Date.now(), windows: [{ minutes: 300, remaining: 54, resetMs: null }] };
    let reject!: (err: string) => void;
    rpc.mockImplementation(async (_cmd, params) => {
      const {provider, action} = params as { provider: string; action: string };
      if (provider !== "minimax" || action === "disconnect") return null;
      if (action === "refresh") return new Promise((_ok, fail) => { reject = fail; });
      return reading;
    });
    await show();
    await click("MiniMax 刷新");
    await act(async () => root.render(null));
    await show();
    await act(async () => reject("limited"));
    expect(document.body.textContent).toContain("54%");
    await click("MiniMax 断开");
    expect(button("MiniMax 查询")).toBeTruthy();
    expect(rpc.mock.calls.filter(([, p]) => (p as { action: string }).action === "refresh")).toHaveLength(1);
  });

  it("只向选中的服务发起一次连接，刷新不重传密钥，错误不回显", async () => {
    await show();
    await click("MiniMax 查询");
    expect(document.body.textContent).toContain("api.minimax.cn");
    input()!.value = value;
    rpc.mockResolvedValueOnce({ observedMs: Date.now(), windows: [
      { minutes: 300, remaining: null, resetMs: null }, { minutes: 10080, remaining: 0, resetMs: null },
    ] });
    await click("连接查询");
    expect(rpc).toHaveBeenLastCalledWith("plan_usage", { provider: "minimax", action: "connect", key: value });
    expect(input()).toBeNull();
    expect(document.body.textContent).toContain("5 小时 不限");
    expect(document.body.textContent).toContain("本周 0%");
    rpc.mockRejectedValueOnce("unknown " + value);
    await click("MiniMax 刷新");
    expect(rpc).toHaveBeenLastCalledWith("plan_usage", { provider: "minimax", action: "refresh", key: null });
    expect(document.body.textContent).toContain("查询失败");
    expect(document.body.innerHTML).not.toContain(value);
    await click("MiniMax 断开");
    expect(button("MiniMax 查询")).toBeTruthy();
  });
});
