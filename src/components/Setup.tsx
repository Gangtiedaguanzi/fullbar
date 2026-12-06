import { useEffect, useRef, useState, type ReactNode } from "react";
import appIcon from "../../src-tauri/icons/128x128.png?inline";
import { checkUpdate, claudeConnect, claudeConnectCancel, claudeReopenBrowser, installUpdate, saveConsent, setAppearance, setAutostart, setClaudeRenew } from "../lib/bridge";
import { type Appearance, getAppearance, onAppearance } from "../lib/theme";
import { useIndicator } from "./Motion";
import { useSetup } from "../lib/hooks";
import { PLATFORM_NAME } from "../lib/view";
import type { Consent, Setup, SourceId } from "../types";
import { EmptyIcon } from "./PlatformPage";
import { PlatformIcon } from "./PlatformIcon";

// 欢迎页（首次启动）和设置页共用的授权清单。界面只放名字、开关和状态词；读什么、连哪个网址都在悬停提示里。

/** 开关（苹果样式）；悬停提示说明它管什么。locked：跟着别的开关走、不能单独点，显示成灰色（用 aria-disabled，悬停提示照常出） */
export function Switch({ on, onChange, label, tip, disabled, locked }: { on: boolean; onChange?: (on: boolean) => void; label: string; tip?: string; disabled?: boolean; locked?: boolean }) {
  return (
    <button type="button" role="switch" className={locked ? "sw locked" : "sw"} aria-checked={on} aria-label={label} data-tip={tip} disabled={disabled}
      aria-disabled={locked || undefined} tabIndex={locked ? -1 : undefined} onClick={locked || !onChange ? undefined : () => onChange(!on)}>
      <i />
    </button>
  );
}

const TIP: Record<keyof Consent | "autostart" | "renew" | "usageCol" | "quotaCol" | "codexQuota", string> = {
  usageCol: "读本机的会话记录，算用量和成本\n只取时间、模型、token 数，不读对话内容，不联网",
  quotaCol: "额度、余额：要读登录信息或连官方接口",
  codex: "读 ~/.codex/sessions 里的会话日志\n额度和套餐也在这些日志里，不联网",
  codexQuota: "Codex 的额度在本机日志里，跟着“记录”走",
  claude: "读 ~/.claude/projects 里的会话日志",
  claudeQuota: "读 Claude Code 的登录信息，查官方额度接口\napi.anthropic.com · 打开面板时，最多每 10 分钟一次",
  agy: "读 ~/.gemini/antigravity 里的会话记录和项目文件夹名",
  agyQuota: "连本机正在运行的 Antigravity 服务\n只连 127.0.0.1，不出本机",
  ds: "读 ~/.dsh/sessions 里的 DeepSeek Harness 会话",
  dsBalance: "查 DeepSeek 官方余额接口\napi.deepseek.com · 最多每 30 分钟一次",
  dsHarnessKey: "从 ~/.dsh/.credentials.yaml 只取 DEEPSEEK_API_KEY 这一项\n只在内存里用，不另存；面板里粘贴的 key 优先",
  updates: "连 github.com 查有没有新版本\n启动后和每 12 小时一次\n关着时，“版本”一行的“检查”仍能手动查一次",
  autostart: "登录系统后自动打开",
  renew: "Claude 登录令牌约 8 小时过期\n过期时在后台运行一次 claude --init-only，让 Claude Code 自己续期\n不发对话、不耗额度，最多每 30 分钟一次",
};

interface Row { id: SourceId; found: boolean; usage: keyof Consent; quota: keyof Consent | null }

const absentTip = (id: SourceId) => `这台电脑上没装 ${PLATFORM_NAME[id]}\n装好后自动开始读取，设置里随时能关`;

/** Claude 没登录过：一键连接（后台运行 claude auth login，浏览器里点一次同意） */
export function ClaudeConnect({ setup, force = false }: { setup: Setup; force?: boolean }): ReactNode {
  const t = setup.tools;
  const s = setup.connect;
  if (s === "done") return <em className="ok">已连接</em>;
  if (!force && t.claudeLogin !== false) return null;
  if (s === "no-cli" || (!t.claudeCli && s === "idle")) return <em data-tip={"没有找到 claude 命令行\n装好 Claude Code 后再点连接"}>未装命令行</em>;
  if (s === "waiting") {
    return (
      <span className="cc">
        <button className="mini-btn" data-tip={"在浏览器里点同意\n浏览器没打开？点一下再开"} onClick={() => void claudeReopenBrowser()}>等待浏览器</button>
        <button className="mini-btn quiet" aria-label="取消连接" onClick={() => void claudeConnectCancel()}>取消</button>
      </span>
    );
  }
  return (
    <button className="mini-btn" data-tip={"没有找到 Claude Code 的登录\n在浏览器里登录一次，Claude Code 自己保存"} onClick={() => void claudeConnect()}>
      {s === "failed" ? "重试" : "连接"}
    </button>
  );
}

function ConsentList({ setup, value, onChange }: { setup: Setup; value: Consent; onChange: (c: Consent) => void }) {
  const t = setup.tools;
  const set = (k: keyof Consent) => (on: boolean) => onChange({ ...value, [k]: on });
  const rows: Row[] = [
    { id: "codex", found: t.codex, usage: "codex", quota: null },
    { id: "claude", found: t.claude || t.claudeCli, usage: "claude", quota: "claudeQuota" },
    { id: "agy", found: t.agy, usage: "agy", quota: "agyQuota" },
    { id: "ds", found: t.ds, usage: "ds", quota: "dsBalance" },
  ];
  return (
    <div className="cl" role="group" aria-label="数据来源">
      <div className="cl-h"><span /><span /><span data-tip={TIP.usageCol}>记录</span><span data-tip={TIP.quotaCol}>额度</span></div>
      {rows.map(r => (
        <div key={r.id} className={`cl-row${r.found ? "" : " dim"}`}>
          <PlatformIcon id={r.id} size={22} />
          <span className="cl-name">
            <span>{PLATFORM_NAME[r.id]}</span>
            {!r.found && <em>未安装</em>}
            {r.id === "claude" && value.claudeQuota && <ClaudeConnect setup={setup} />}
          </span>
          {/* 没装的工具：开关显示成灰色、不能点（授权照旧留着，装好后自动开始读，设置里随时能关） */}
          <Switch on={value[r.usage]} onChange={set(r.usage)} locked={!r.found} label={`${PLATFORM_NAME[r.id]} 记录`} tip={r.found ? TIP[r.usage] : absentTip(r.id)} />
          {r.quota
            ? <Switch on={value[r.quota]} onChange={set(r.quota)} locked={!r.found} label={`${PLATFORM_NAME[r.id]} 额度`} tip={r.found ? TIP[r.quota] : absentTip(r.id)} />
            : <Switch on={value[r.usage]} locked label={`${PLATFORM_NAME[r.id]} 额度`} tip={r.found ? TIP.codexQuota : absentTip(r.id)} />}
        </div>
      ))}
      {t.ds && (
        <div className={`cl-row sub${value.dsBalance ? "" : " dim"}`}>
          <span />
          <span className="cl-name"><span>使用 Harness 的 key</span></span>
          <span />
          <Switch on={value.dsHarnessKey && value.dsBalance} onChange={set("dsHarnessKey")} label="使用 DeepSeek Harness 的 key" tip={TIP.dsHarnessKey} disabled={!value.dsBalance} />
        </div>
      )}
    </div>
  );
}

function PlainRow({ label, tip, children }: { label: string; tip?: string; children: ReactNode }) {
  return (
    <div className="cl-row plain">
      <span className="cl-name"><span data-tip={tip}>{label}</span></span>
      {children}
    </div>
  );
}

/** 首次启动：一页列清楚读什么、连哪里，点一次"开始使用"全部授权（也可以先关掉某项） */
export function Welcome({ setup }: { setup: Setup }) {
  const [c, setC] = useState<Consent>(() => ({ ...setup.defaults, dsHarnessKey: setup.defaults.dsHarnessKey && setup.tools.dsHarnessKey }));
  const [auto, setAuto] = useState(true);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const start = async () => {
    setBusy(true);
    try {
      await saveConsent(c, auto);
    } catch (e) {
      // 授权已经存下了，只是开机启动没写成：提示一下，不挡住使用
      setErr(typeof e === "string" ? e : "没能设置开机启动");
      setBusy(false);
    }
  };
  return (
    <section className="welcome" aria-label="欢迎">
      <div className="w-head">
        <img src={appIcon} width={56} height={56} alt="" />
        <h2>欢迎使用</h2>
      </div>
      <ConsentList setup={setup} value={c} onChange={setC} />
      <div className="cl">
        <PlainRow label="开机启动" tip={TIP.autostart}><Switch on={auto} onChange={setAuto} label="开机启动" tip={TIP.autostart} /></PlainRow>
        <PlainRow label="检查更新" tip={TIP.updates}><Switch on={c.updates} onChange={on => setC({ ...c, updates: on })} label="检查更新" tip={TIP.updates} /></PlainRow>
      </div>
      <button className="cta" disabled={busy} onClick={() => void start()} data-tip={err ?? "随时可以在设置里改"}>开始使用</button>
    </section>
  );
}

const LOOKS = [["system", "跟随系统"], ["dark", "深色"], ["light", "浅色"]] as const;

/** 外观：跟随系统 / 深色 / 浅色（分段控件，和活动区的每天 / 每周 / 累计同一种） */
function AppearanceSeg() {
  const [a, setA] = useState<Appearance>(getAppearance);
  useEffect(() => onAppearance(setA), []);
  const seg = useRef<HTMLDivElement>(null);
  useIndicator(seg, a);
  return (
    <div className="seg" ref={seg} role="group" aria-label="外观">
      <span className="ind" />
      {LOOKS.map(([v, l]) => <button key={v} aria-pressed={a === v} onClick={() => void setAppearance(v)}>{l}</button>)}
    </div>
  );
}

/** 设置：和欢迎页同一张清单，改了立即生效 */
export function SettingsPage() {
  const setup = useSetup();
  if (!setup) return <section className="empty-state" />;
  const c = setup.consent ?? setup.defaults;
  const save = (n: Consent) => void saveConsent(n);
  const u = setup.update;
  return (
    <section className="settings" aria-label="设置">
      <ConsentList setup={setup} value={c} onChange={save} />
      <div className="cl">
        <PlainRow label="Claude 后台续期" tip={TIP.renew}>
          <Switch on={setup.claudeRenew && c.claudeQuota} onChange={on => void setClaudeRenew(on)} label="Claude 后台续期" tip={TIP.renew} disabled={!c.claudeQuota} />
        </PlainRow>
        <PlainRow label="开机启动" tip={TIP.autostart}><Switch on={setup.autostart} onChange={on => void setAutostart(on)} label="开机启动" tip={TIP.autostart} /></PlainRow>
        <PlainRow label="外观" tip={"跟随系统：Windows / macOS 换深浅色时跟着换"}><AppearanceSeg /></PlainRow>
        <PlainRow label="检查更新" tip={TIP.updates}><Switch on={c.updates} onChange={on => save({ ...c, updates: on })} label="检查更新" tip={TIP.updates} /></PlainRow>
        <PlainRow label="版本">
          <span className="cl-val">
            {u.state === "available" && u.version ? <button className="mini-btn" onClick={() => void installUpdate()} data-tip="下载并安装，装好后自动重启">更新到 {u.version}</button>
              : u.state === "downloading" ? <em>正在更新</em>
              : u.state === "move" ? <em data-tip={`有新版本${u.version ? " " + u.version : ""}\n从 dmg 或“下载”文件夹里直接打开的 App 不能自动更新\n先把它拖进“应用程序”文件夹再打开`}>先移到应用程序</em>
              : u.state === "failed" ? <button className="mini-btn" onClick={() => void installUpdate()} data-tip="上次没装成，点一下重试">重试更新</button>
              : u.state === "checking" ? <em>检查中</em>
              : u.state === "latest" ? <em>已是最新</em>
              : u.state === "unreachable" ? <em data-tip={"这次没连上 github.com\n过一会儿再试"}>暂时无法检查</em>
              : <button className="mini-btn quiet" onClick={() => void checkUpdate()} data-tip={"连 github.com 查一次有没有新版本\n“检查更新”关着也只查这一次"}>检查</button>}
            <span className="num">{setup.version}</span>
          </span>
        </PlainRow>
      </div>
    </section>
  );
}

/** 平台页：用户没授权读这个平台的记录 */
export function OffPage({ id }: { id: SourceId }) {
  const setup = useSetup();
  const c = setup?.consent;
  const key = id as keyof Consent;
  return (
    <section className="empty-state" data-tip="没有授权读这个平台的本机记录">
      <EmptyIcon kind="key" />
      <h4>{PLATFORM_NAME[id]} 未开启</h4>
      {c && <button className="pill-btn" onClick={() => void saveConsent({ ...c, [key]: true })}>开启</button>}
    </section>
  );
}
