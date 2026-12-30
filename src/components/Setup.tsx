import { Fragment, useEffect, useRef, useState, type ReactNode } from "react";
import appIcon from "../../src-tauri/icons/128x128.png?inline";
import { checkUpdate, claudeConnect, claudeConnectCancel, claudeReopenBrowser, installUpdate, saveConsent, setAppearance, setAutostart, setClaudeRenew, setPlatformVisible, setDesktop, showMenuOption, DEFAULT_DESKTOP } from "../lib/bridge";
import { type Appearance, getAppearance, onAppearance } from "../lib/theme";
import { useIndicator } from "./Motion";
import { PLATFORM_NAME, PLATFORMS, SOURCES } from "../lib/platforms";
import type { Consent, Desktop, Setup, SourceId } from "../types";
import { PlatformIcon } from "./PlatformIcon";
import type { AgentId } from "../lib/subscriptions";
import { PlanUsage } from "./PlanUsage";

// 欢迎页（首次启动）和设置页共用的授权清单。界面只放名字、开关和状态词；读什么、连哪个网址都在悬停提示里。

/** 开关（苹果样式）；悬停提示说明它管什么。locked：跟着别的开关走、不能单独点，显示成灰色（用 aria-disabled，悬停提示照常出） */
export function Switch({ on, onChange, label, tip, disabled, locked }: { on: boolean; onChange?: (on: boolean) => void; label: string; tip?: string; disabled?: boolean; locked?: boolean }) {
  return (
    <button type="button" role="switch" className={locked ? "sw locked" : "sw"} aria-checked={on} aria-label={label} aria-description={tip} data-tip={tip} disabled={disabled}
      aria-disabled={locked || undefined} tabIndex={locked ? -1 : undefined} onClick={locked || !onChange ? undefined : () => onChange(!on)}>
      <i />
    </button>
  );
}

const TIP = {
  usageCol: "读本机的会话记录，算用量和成本\n仅取时间、模型、用量、会话标识和项目名，不联网",
  quotaCol: "额度、余额：要读登录信息或连官方接口",
  dsHarnessKey: "从 ~/.dsh/.credentials.yaml 只取 DEEPSEEK_API_KEY 这一项\n只在内存里用，不另存；面板里粘贴的 key 优先",
  updates: "启动时及每 12 小时从 github.com 检查更新\n关闭后仍可手动检查",
  autostart: "登录系统后自动打开",
  renew: "登录过期后由 Claude Code 后台续期\n不发对话、不耗额度，最多每 30 分钟一次",
};

const absentTip = (id: SourceId) => `未检测到 ${PLATFORM_NAME[id]}\n首次发现时需确认读取权限`;
const installed = (s: Setup, id: SourceId) => s.tools[id] || (id === "claude" && s.tools.claudeCli);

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
        <button className="mini-btn" data-tip="等待浏览器授权，可重新打开登录页" onClick={() => void claudeReopenBrowser()}>等待授权</button>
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

function ConsentList({ setup, value, onChange, hidden, ids = SOURCES }: {
  setup: Setup; value: Consent; onChange: (c: Consent, key: keyof Consent) => void; hidden?: SourceId[]; ids?: SourceId[];
}) {
  const t = setup.tools;
  const hasQuota = ids.some(id => PLATFORMS[id].quota);
  const set = (k: keyof Consent) => (on: boolean) => {
    const next = { ...value, [k]: on };
    if (k === "dsBalance" && !on) next.dsHarnessKey = false;
    onChange(next, k);
  };
  return (
    <div className={hidden ? "cl with-display" : hasQuota ? "cl" : "cl usage-only"} role="group" aria-label="数据来源">
      <div className="cl-h"><span /><span />{hidden && <span data-tip="只影响界面，隐藏后继续记录已授权的用量">显示</span>}<span data-tip={TIP.usageCol}>记录</span>{hasQuota && <span data-tip={TIP.quotaCol}>额度</span>}</div>
      {ids.map(id => {
        const { name, quota, usageTip, quotaTip } = PLATFORMS[id];
        const found = installed(setup, id);
        const canSetQuota = found || (id === "ds" && !!hidden);
        return (
          <Fragment key={id}>
            <div className={`cl-row${found ? "" : " dim"}`}>
              <PlatformIcon id={id} size={22} />
              <span className="cl-name">
                <span>{name}</span>
                {!found && <em>未安装</em>}
                {id === "claude" && found && value.claudeQuota && !setup.pendingPlatforms.includes(id) && <ClaudeConnect setup={setup} />}
              </span>
              {hidden && <Switch on={!hidden.includes(id)} onChange={on => void setPlatformVisible(id, on)} label={`${name} 显示`}
                tip={"控制胶囊、标签栏、总览和任务中的显示\n隐藏后仍记录已授权的用量"} />}
              <Switch on={value[id]} onChange={set(id)} locked={!found && !value[id]} label={`${name} 记录`} tip={found ? usageTip : absentTip(id)} />
              {quota
                ? <Switch on={value[quota]} onChange={set(quota)} locked={(!canSetQuota && !value[quota]) || quota === id} label={`${name} 额度`} tip={canSetQuota ? quotaTip : absentTip(id)} />
                : hasQuota ? <span /> : null}
            </div>
            {id === "ds" && t.ds && (
              <div className={`cl-row sub${value.dsBalance ? "" : " dim"}`}>
                <span />
                <span className="cl-name"><span>使用 Harness 的 key</span></span>
                {hidden && <span />}
                <span />
                <Switch on={value.dsHarnessKey && value.dsBalance} onChange={set("dsHarnessKey")} label="使用 DeepSeek Harness 的 key" tip={TIP.dsHarnessKey} disabled={!value.dsBalance} />
              </div>
            )}
          </Fragment>
        );
      })}
    </div>
  );
}

function PlainRow({ label, tip, hint, children }: { label: string; tip?: string; hint?: string; children: ReactNode }) {
  return (
    <div className="cl-row plain">
      <span className="cl-name"><span data-tip={tip}>{label}</span>{hint && <em data-tip={tip}>{hint}</em>}</span>
      {children}
    </div>
  );
}

/** 新工具只允许用户确认当前展示的行，不重置原有平台、开机启动或更新设置。 */
export function Welcome({ setup, review = false }: { setup: Setup; review?: boolean }) {
  const [shown] = useState(() => review ? setup.pendingPlatforms : SOURCES.filter(id => installed(setup, id)));
  const [c, setC] = useState<Consent>(() => {
    if (review && setup.consent) return { ...setup.consent };
    const initial = { ...setup.defaults, dsHarnessKey: setup.defaults.dsHarnessKey && setup.tools.dsHarnessKey };
    for (const id of SOURCES) {
      if (shown.includes(id)) continue;
      initial[id] = false;
      const key = PLATFORMS[id].quota;
      if (key) initial[key] = false;
      if (id === "ds") initial.dsHarnessKey = false;
    }
    return initial;
  });
  const [auto, setAuto] = useState(true);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const start = async (skip = false) => {
    setBusy(true);
    try {
      await saveConsent(skip && setup.consent ? setup.consent : c, review ? undefined : auto, shown);
    } catch (e) {
      // 授权已经存下了，只是开机启动没写成：提示一下，不挡住使用
      setErr(typeof e === "string" ? e : "没能设置开机启动");
      setBusy(false);
    }
  };
  return (
    <section className="welcome" aria-label={review ? "确认读取权限" : "欢迎"}>
      <div className="w-head">
        <img src={appIcon} width={56} height={56} alt="" />
        <h2>{review ? "确认读取权限" : "欢迎使用"}</h2>
      </div>
      <div className="w-options" role="group" aria-label="权限选项" tabIndex={0}>
        <ConsentList setup={setup} value={c} onChange={setC} ids={review ? shown : SOURCES} />
        {!review && <div className="cl">
          <PlainRow label="开机启动" tip={TIP.autostart}><Switch on={auto} onChange={setAuto} label="开机启动" tip={TIP.autostart} /></PlainRow>
          <PlainRow label="检查更新" tip={TIP.updates}><Switch on={c.updates} onChange={on => setC({ ...c, updates: on })} label="检查更新" tip={TIP.updates} /></PlainRow>
        </div>}
      </div>
      {review && <button className="pill-btn" disabled={busy} onClick={() => void start(true)}>暂不开启</button>}
      <button className="cta" disabled={busy} onClick={() => void start()} data-tip={err ?? "随时可以在设置里改"}>{review ? "保存选择" : "开始使用"}</button>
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

function IdleSeg({ value }: { value: Desktop["idleMinutes"] }) {
  const ref = useRef<HTMLDivElement>(null);
  useIndicator(ref, String(value));
  return <div className="seg" role="group" aria-label="面板自动收起" ref={ref}>
    <span className="ind" />
    {([1, 5, 0] as const).map(n => <button key={n} aria-pressed={value === n}
      onClick={() => void setDesktop("idleMinutes", n)}>{n ? n + " 分钟" : "从不"}</button>)}
  </div>;
}

/** 设置：和欢迎页同一张清单，改了立即生效 */
export function SettingsPage({ setup, hidden, desktop = DEFAULT_DESKTOP, open = true, focusPlan }: { focusPlan?: AgentId; setup: Setup; hidden: SourceId[]; desktop?: Desktop; open?: boolean }) {
  const c = setup.consent ?? setup.defaults;
  const save = (n: Consent, key: keyof Consent) => void saveConsent(n, undefined, [], key);
  const u = setup.update;
  const mac = showMenuOption();
  const capTip = mac ? "关闭后可从菜单栏打开面板\n图标被挡时，在访达中再次打开 FullBar" : "关闭后仍可从系统托盘打开面板";
  const menuTip = "有剩余额度时在图标旁显示百分比\n关闭可节省空间，图标仍可能被刘海遮挡";
  return (
    <section className="settings" aria-label="设置">
      <ConsentList setup={setup} value={c} onChange={save} hidden={hidden} />
      <PlanUsage open={open} focus={focusPlan} />
      <div className="cl">
        <PlainRow label="桌面胶囊" tip={capTip} hint={mac ? "访达重开 FullBar" : undefined}>
          <Switch label="桌面胶囊" tip={capTip} on={desktop.capsuleVisible} onChange={v => void setDesktop("capsuleVisible", v)} />
        </PlainRow>
        {mac && <PlainRow label="菜单栏百分比" tip={menuTip}>
          <Switch label="菜单栏百分比" tip={menuTip} on={desktop.menuPercent} onChange={v => void setDesktop("menuPercent", v)} />
        </PlainRow>}
        <PlainRow label="面板自动收起" tip={desktop.panelPinned ? "面板已固定，自动收起暂停" : "鼠标离开面板后计时，固定时暂停"}>
          <IdleSeg value={desktop.idleMinutes} />
        </PlainRow>
        <PlainRow label="Claude 后台续期" tip={TIP.renew}>
          <Switch on={setup.claudeRenew && c.claudeQuota} onChange={on => void setClaudeRenew(on)} label="Claude 后台续期" tip={TIP.renew} disabled={!c.claudeQuota} />
        </PlainRow>
        <PlainRow label="开机启动" tip={TIP.autostart}><Switch on={setup.autostart} onChange={on => void setAutostart(on)} label="开机启动" tip={TIP.autostart} /></PlainRow>
        <PlainRow label="外观" tip={"跟随系统：Windows / macOS 换深浅色时跟着换"}><AppearanceSeg /></PlainRow>
        <PlainRow label="检查更新" tip={TIP.updates}><Switch on={c.updates} onChange={on => save({ ...c, updates: on }, "updates")} label="检查更新" tip={TIP.updates} /></PlainRow>
        <PlainRow label="版本">
          <span className="cl-val">
            {u.state === "available" && u.version ? <button className="mini-btn" onClick={() => void installUpdate()} data-tip={`下载并安装 ${u.version}，完成后自动重启`}>更新</button>
              : u.state === "downloading" ? <em>正在更新</em>
              : u.state === "move" ? <em data-tip={`新版本${u.version ? " " + u.version : ""}\n移至“应用程序”后可自动更新`}>待移至应用程序</em>
              : u.state === "failed" ? <button className="mini-btn" onClick={() => void installUpdate()} data-tip="上次没装成，点一下重试">重试更新</button>
              : u.state === "checking" ? <em>检查中</em>
              : u.state === "latest" ? <em>已是最新</em>
              : u.state === "unreachable" ? <em data-tip={"这次没连上 github.com\n过一会儿再试"}>暂时无法检查</em>
              : <button className="mini-btn quiet" onClick={() => void checkUpdate()} data-tip={"连 github.com 查一次有没有新版本\n“检查更新”关着也只查这一次"}>检查</button>}
            <span className="num">{setup.version}{u.state === "available" && u.version && ` → ${u.version}`}</span>
          </span>
        </PlainRow>
      </div>
    </section>
  );
}
