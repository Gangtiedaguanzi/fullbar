//! FullBar（原名 Usage Cockpit）：屏幕边的悬浮胶囊 + 毛玻璃面板。
//! 两个窗口：capsule（常驻，显示当前平台的周额度）和 panel（点胶囊开合）。
//! App 运行时只写自己的数据目录（设置、各平台账本），不改别的程序的配置。
//! 仅按授权请求额度和余额。中国区个人订阅由用户单独手动查询。

mod agy;
mod backdrop;
mod claude;
mod codex;
mod common;
mod ds;
mod devdump;
mod desktop;
mod grok;
mod agent_db;
mod workbuddy;
// Mac 的全屏判断；纯计算部分各平台都跑测试
#[cfg(any(target_os = "macos", test))]
mod fullscreen;
mod placement;
mod platforms;
mod plans;
mod winfx;

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, RunEvent, State, WebviewWindow, WindowEvent};

use common::consent::{self, Consent};
use common::service::{now_ms, Service};
use common::snapshot::PlatformSnapshot;
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_updater::UpdaterExt as _;

const CAPSULE: &str = "capsule";
const PANEL: &str = "panel";
/// 胶囊窗口（含 6px 透明边，给阴影留位置）
const CAPSULE_SIZE: (f64, f64) = (236.0, 68.0);
const ORB_SIZE: (f64, f64) = (68.0, 68.0);
const CAPSULE_MARGIN: f64 = 6.0;
const PANEL_SIZE: (f64, f64) = (580.0, 624.0);
/// 和前端 --r-panel 保持一致
pub(crate) const PANEL_RADIUS: f64 = 20.0;
/// 面板用不用系统 Acrylic 实时模糊。关掉：窗口全透明，圆角由前端 CSS 画（抗锯齿、换屏换缩放都不走样），
/// 底色是深色半透明。打开：有实时模糊，但 Acrylic 只能是矩形，要靠 SetWindowRgn 裁圆角，
/// 裁出来的边没有抗锯齿，窗口换到缩放比例不同的屏幕时区域还会对不上（12-05 用户在 4K 屏上看到）。
/// Mac：原生 NSVisualEffectView 自带圆角（apply_vibrancy 的 radius），没有 Windows 那些问题，用系统模糊；
/// Windows 用"仿 Mica"（backdrop.rs）。
const PANEL_SYSTEM_BLUR: bool = cfg!(target_os = "macos");
/// 收起面板时先让前端播收回动画，再真正隐藏窗口（比前端动画略长）
const PANEL_CLOSE_DELAY: Duration = Duration::from_millis(240);

#[derive(Clone, Default, Serialize, Deserialize)]
struct Settings {
    /// 旧版只记一个物理坐标（M3 起改按显示器记相对位置，见 placement.rs；这个只在没有新记录时用一次）
    capsule_pos: Option<(i32, i32)>,
    /// 显示器名 → 胶囊在这台显示器工作区里的相对位置
    #[serde(default)]
    capsule_at: HashMap<String, (f64, f64)>,
    /// 胶囊最后待在哪台显示器
    #[serde(default)]
    capsule_mon: Option<String>,
    folded: bool,
    pinned: Option<bool>,
    #[serde(default)]
    desktop: desktop::Desktop,
    /// 只在本次运行中标识计时设置，不进配置文件。
    #[serde(skip)]
    idle_revision: u64,
    /// Claude 令牌过期时在后台跑一次 `claude --init-only` 让它自己续期
    /// （老用户默认关，12-05 用户定；M4 起新用户在欢迎页点"开始使用"时打开）
    #[serde(default)]
    claude_renew: bool,
    /// 授权（见 common/consent.rs）；None = 还没在欢迎页点"开始使用"
    #[serde(default)]
    consent: Option<Consent>,
    /// 只影响展示，不参与读取或额度查询。
    #[serde(default)]
    hidden_platforms: BTreeSet<String>,
    /// 确认过的工具，包括明确拒绝。未安装时欢迎页的预选值不代表授权。
    #[serde(default)]
    reviewed_platforms: BTreeSet<String>,
    /// 只查余额、没装 Harness 的用户，不能顺带授权日后安装的 Harness。
    #[serde(default)]
    standalone_ds_balance: bool,
    /// M4 起写 4，0.2.0 起写 5。未完成欢迎页的用户即使写过偏好也仍须确认。
    #[serde(default)]
    schema: u32,
    /// 外观：system（跟随系统）| dark | light。12-06 加；旧设置文件没有这个字段 = 跟随系统
    #[serde(default)]
    appearance: String,
}

/// 外观设置只认这三个值，其余（含旧文件里的空串）都当跟随系统
fn appearance(v: &str) -> &'static str {
    match v {
        "dark" => "dark",
        "light" => "light",
        _ => "system",
    }
}

const SETTINGS_SCHEMA: u32 = 5;
// 只有 M4 之前的用户能沿用旧授权。以后提高 SETTINGS_SCHEMA 不能跳过未完成的欢迎页。
const FIRST_CONSENT_SCHEMA: u32 = 4;

/// 首次启动欢迎页和设置页要的东西
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Setup {
    /// None：显示欢迎页
    consent: Option<Consent>,
    /// 欢迎页的默认勾选
    defaults: Consent,
    tools: consent::Tools,
    pending_platforms: Vec<&'static str>,
    autostart: bool,
    claude_renew: bool,
    /// Claude 一键连接的进度（idle | waiting | done | failed | no-cli）
    connect: &'static str,
    version: String,
    update: UpdateState,
}

/// 更新：idle | checking（手动检查中）| latest（已是最新）| unreachable（没查成）| available（有新版本）
/// | move（有新版本，但 App 在装不上的位置）| downloading | failed；version 是新版本号
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateState {
    state: &'static str,
    version: Option<String>,
}

struct AppState {
    /// 每个平台一个后台线程
    services: Vec<Arc<Service>>,
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    material: String,
    last_settings_save: Mutex<Option<Instant>>,
    save_failed: AtomicBool,
    /// 面板的逻辑开合（收回动画期间窗口还可见，但已算"关"）
    panel_open: AtomicBool,
    /// 面板在胶囊上方（屏幕下沿放不下时）：动画从下往上长
    panel_above: AtomicBool,
    /// 每次开 / 关加一；延迟隐藏前核对，期间又被打开就不隐藏
    panel_gen: AtomicU64,
    /// Claude 后台续期开关（和 settings.claude_renew 同步，后台线程直接读）
    claude_renew: Arc<AtomicBool>,
    /// 面板"仿 Mica"背景（壁纸模糊图，见 backdrop.rs）
    backdrop: Arc<backdrop::Backdrop>,
    /// 胶囊最后一次被移动的时间（拖完停稳后贴边、记位置）
    capsule_moved: Mutex<Option<Instant>>,
    /// 胶囊中心在面板里的横向位置（CSS 像素，f64 的位）
    panel_anchor: AtomicU64,
    tray_point: Mutex<Option<(f64, f64)>>,
    menu: Mutex<MenuSelection>,
    /// Claude 一键连接（后台 `claude auth login`）
    connector: Arc<claude::connect::Connector>,
    /// 开发版和测试版不真的写开机启动项（只记在内存里），见 autostart_dry()
    autostart_mem: AtomicBool,
    update: Mutex<UpdateState>,
}

impl AppState {
    fn service(&self, id: &str) -> Option<&Arc<Service>> {
        self.services.iter().find(|s| s.id == id)
    }
    fn refresh_all(&self) {
        for s in &self.services {
            s.refresh(false);
        }
    }
    fn pinned(&self) -> bool {
        self.settings.lock().ok().and_then(|s| s.pinned).unwrap_or(true)
    }
    fn desktop(&self) -> desktop::Desktop {
        self.settings.lock().map(|s| s.desktop).unwrap_or_default()
    }
    fn folded(&self) -> bool {
        self.settings.lock().map(|s| s.folded).unwrap_or(false)
    }
    fn save_settings(&self) {
        let Ok(s) = self.settings.lock() else { return };
        // 写入失败仍按本次选择执行（尤其是撤回授权），并明确提示重启后可能失效。
        let result = write_settings(&self.settings_path, &s);
        self.save_failed.store(result.is_err(), Ordering::SeqCst);
        if let Ok(mut t) = self.last_settings_save.lock() {
            *t = Some(Instant::now());
        }
    }
}

fn write_settings(path: &std::path::Path, s: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    fs::rename(tmp, path)
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UiState {
    material: String,
    save_failed: bool,
    hidden_platforms: BTreeSet<String>,
    pinned: bool,
    desktop: desktop::Desktop,
    panel_generation: u64,
    idle_revision: u64,
    folded: bool,
    panel_visible: bool,
    panel_above: bool,
    claude_renew: bool,
    /// 已经在欢迎页点过"开始使用"
    consented: bool,
    /// 外观：system | dark | light（两个窗口都按它换主题）
    appearance: &'static str,
}

/// 展开事件：面板在胶囊上方？胶囊中心在面板里的横向位置（CSS 像素，展开 / 收起动画从这里长出、缩回）
#[derive(Clone, Serialize)]
struct PanelOpen {
    above: bool,
    anchor: f64,
}

/// 启动很早时（setup 里 manage 之前）前端就可能来要界面状态：那时返回 None，不 panic
fn try_ui_state(app: &AppHandle) -> Option<UiState> {
    let st = app.try_state::<AppState>()?;
    let (hidden_platforms, desktop, idle_revision) = {
        let s = st.settings.lock().ok()?;
        (s.hidden_platforms.clone(), s.desktop, s.idle_revision)
    };
    Some(UiState {
        material: st.material.clone(),
        save_failed: st.save_failed.load(Ordering::SeqCst),
        hidden_platforms,
        pinned: st.pinned(),
        desktop,
        idle_revision,
        panel_generation: st.panel_gen.load(Ordering::SeqCst),
        folded: st.folded(),
        panel_visible: st.panel_open.load(Ordering::SeqCst),
        panel_above: st.panel_above.load(Ordering::SeqCst),
        claude_renew: st.claude_renew.load(Ordering::SeqCst),
        consented: consent::decided(),
        appearance: appearance(&st.settings.lock().map(|s| s.appearance.clone()).unwrap_or_default()),
    })
}

fn emit_ui(app: &AppHandle) {
    if let Some(u) = try_ui_state(app) {
        let _ = app.emit("ui-state", u);
    }
}

fn window(app: &AppHandle, label: &str) -> Option<WebviewWindow> {
    app.get_webview_window(label)
}

// ------------------------------------------------------------------ 屏幕坐标

/// 摆窗口用的坐标单位。Windows：物理像素（多块屏、缩放比例不同也在同一个坐标系里）。
/// Mac：点（= 逻辑像素）。Mac 上 Tauri 给的"物理像素"是每块屏按自己的缩放比例乘出来的：Retina 本（2 倍）接一块普通屏（1 倍）时，
/// 两块屏的物理坐标会重叠、对不上，胶囊和面板会被摆到错的屏上、贴错边。点是系统统一的全局坐标（左上角原点，和 CGEvent 一致）。
const UNIT_IS_POINT: bool = cfg!(target_os = "macos");

/// 一个逻辑像素（CSS 像素）等于多少个坐标单位
fn unit_scale(scale: f64) -> f64 {
    if UNIT_IS_POINT {
        1.0
    } else {
        scale
    }
}

/// 窗口外框 (x, y, w, h)，单位见 UNIT_IS_POINT
fn win_rect(w: &WebviewWindow) -> tauri::Result<placement::Rect> {
    let p = w.outer_position()?;
    let s = w.outer_size()?;
    let k = if UNIT_IS_POINT { w.scale_factor()? } else { 1.0 };
    let r = |v: f64| (v / k).round() as i32;
    Ok((r(p.x as f64), r(p.y as f64), r(s.width as f64), r(s.height as f64)))
}

fn set_win_pos(w: &WebviewWindow, x: i32, y: i32) -> tauri::Result<()> {
    if UNIT_IS_POINT {
        w.set_position(LogicalPosition::new(x as f64, y as f64))
    } else {
        w.set_position(PhysicalPosition::new(x, y))
    }
}

fn set_win_size(w: &WebviewWindow, width: i32, height: i32) -> tauri::Result<()> {
    if UNIT_IS_POINT {
        w.set_size(LogicalSize::new(width as f64, height as f64))
    } else {
        w.set_size(PhysicalSize::new(width as u32, height as u32))
    }
}

/// 显示器的工作区（去掉任务栏 / 菜单栏和程序坞），单位见 UNIT_IS_POINT
fn mon_area(m: &tauri::Monitor) -> placement::Rect {
    let a = m.work_area();
    let k = if UNIT_IS_POINT { m.scale_factor() } else { 1.0 };
    let r = |v: f64| (v / k).round() as i32;
    (r(a.position.x as f64), r(a.position.y as f64), r(a.size.width as f64), r(a.size.height as f64))
}

/// 窗口所在显示器的工作区，单位见 UNIT_IS_POINT
fn work_area(w: &WebviewWindow) -> (i32, i32, i32, i32) {
    let m = w.current_monitor().ok().flatten().or_else(|| w.primary_monitor().ok().flatten());
    match m {
        Some(m) => mon_area(&m),
        None => (0, 0, 1920, 1080),
    }
}

/// 面板放在胶囊下面还是上面、多高（物理像素，area = 工作区的 y 和高）。哪边放得下就照旧（先看下面）；
/// 上下都放不下（矮屏、胶囊在中间）就放空间大的一边并缩矮到放得下（不低于 min_h），
/// 不然面板会被挤到屏幕边、整个压住胶囊，胶囊点不到、面板也收不起来。
fn panel_side(pill_top: i32, pill_bottom: i32, gap: i32, ph: i32, area: (i32, i32), edge: i32, min_h: i32) -> (bool, i32) {
    let (wy, wh) = area;
    let fits_below = pill_bottom + gap + ph <= wy + wh;
    if fits_below || pill_top - gap - ph >= wy {
        return (fits_below, ph);
    }
    let below = wy + wh - pill_bottom >= pill_top - wy;
    let room = if below { wy + wh - edge - pill_bottom - gap } else { pill_top - gap - wy - edge };
    (below, ph.min(room).max(min_h))
}

fn tray_position(app: &AppHandle, panel: &WebviewWindow) -> (placement::Rect, placement::Rect, f64) {
    let click = app.state::<AppState>().tray_point.lock().ok().and_then(|p| *p);
    let rect = app.tray_by_id("main").and_then(|t| t.rect().ok().flatten());
    // Mac 的点击坐标来自 CoreGraphics（点），图标却是物理像素，不能套用胶囊的倍率。
    let point = if UNIT_IS_POINT { click } else {
        rect.as_ref().map(|r| {
            let p = r.position.to_physical::<f64>(1.0);
            let s = r.size.to_physical::<f64>(1.0);
            (p.x + s.width / 2.0, p.y + s.height / 2.0)
        }).or(click)
    };
    let monitor = point.and_then(|(x,y)| panel.monitor_from_point(x,y).ok().flatten())
        .or_else(|| panel.current_monitor().ok().flatten())
        .or_else(|| panel.primary_monitor().ok().flatten());
    let area = monitor.as_ref().map(mon_area).unwrap_or((0,0,1920,1080));
    let dpi = monitor.as_ref().map(|m| m.scale_factor()).unwrap_or(1.0);
    let scale = unit_scale(dpi);
    let icon = rect.and_then(|r| {
        let p = r.position.to_physical::<f64>(dpi);
        let s = r.size.to_physical::<f64>(dpi);
        let k = if UNIT_IS_POINT { dpi } else { 1.0 };
        let (x,y,w,h) = (p.x/k, p.y/k, s.width/k, s.height/k);
        if w <= 0.0 || h <= 0.0 || (UNIT_IS_POINT && click.is_some_and(|(cx,cy)| cx < x-8.0 || cx > x+w+8.0 || cy < y-8.0 || cy > y+h+8.0)) { return None; }
        Some((x.round() as i32,y.round() as i32,w.round() as i32,h.round() as i32))
    }).or_else(|| click.map(|(x,y)| (x as i32,y as i32,1,1)))
        .unwrap_or((area.0+area.2-24, if UNIT_IS_POINT {area.1} else {area.1+area.3}, 1,1));
    (area, icon, scale)
}

fn place_panel(app: &AppHandle) -> tauri::Result<()> {
    let (Some(cap), Some(panel)) = (window(app, CAPSULE), window(app, PANEL)) else { return Ok(()) };
    if !app.state::<AppState>().desktop().capsule_visible {
        let (area, icon, scale) = tray_position(app, &panel);
        let (rect, above, anchor) = desktop::tray_panel(area, icon, scale);
        return position_panel(app, &panel, rect, above, anchor);
    }
    let (cx, cy, cw, ch) = win_rect(&cap)?;
    let scale = unit_scale(cap.scale_factor()?);
    let (wx, wy, ww, wh) = work_area(&cap);
    let px = |v: f64| (v * scale).round() as i32;
    let pw = px(PANEL_SIZE.0).min(ww - px(16.0)).max(1);
    let ph = px(PANEL_SIZE.1).min(wh - px(24.0)).max(1);
    let margin = px(CAPSULE_MARGIN);
    let gap = px(8.0);
    let pill_center = cx + cw / 2;
    let pill_top = cy + margin;
    let pill_bottom = cy + ch - margin;
    // 面板以胶囊为中心（贴着屏幕边时被挤回屏幕里，展开动画的起点跟着胶囊走，见 panel_anchor）
    let mut x = pill_center - pw / 2;
    let (below, ph) = panel_side(pill_top, pill_bottom, gap, ph, (wy, wh), px(8.0), px(240.0));
    let mut y = if below { pill_bottom + gap } else { pill_top - gap - ph };
    let ph = ph.min(wh - 2 * gap).max(1);
    x = x.clamp(wx + gap, (wx + ww - pw - gap).max(wx + gap));
    y = y.clamp(wy + gap, (wy + wh - ph - gap).max(wy + gap));
    position_panel(app, &panel, (x, y, pw, ph), !below, (pill_center - x) as f64 / scale)
}

fn position_panel(app: &AppHandle, panel: &WebviewWindow, (x, y, pw, ph): placement::Rect, above: bool, anchor: f64) -> tauri::Result<()> {
    // 先挪到目标显示器、再定大小、再放一次位置：跨缩放比例不同的显示器时，系统会按比例把窗口再缩放一次
    // （先定大小再挪，在 150% → 175% 的屏上面板会被放大 1.17 倍、超出屏幕）
    set_win_pos(panel, x, y)?;
    set_win_size(panel, pw, ph)?;
    set_win_pos(panel, x, y)?;
    app.state::<AppState>().panel_above.store(above, Ordering::SeqCst);
    app.state::<AppState>().panel_anchor.store(anchor.to_bits(), Ordering::SeqCst);
    request_backdrop(app, panel, x, y);
    if app.state::<AppState>().material != "none" {
        winfx::round_window(panel, PANEL_RADIUS);
    }
    Ok(())
}

/// 面板背景：告诉后台面板现在在哪台显示器、哪个位置（物理像素），它按需重做壁纸模糊图并推给前端
fn request_backdrop(app: &AppHandle, panel: &WebviewWindow, x: i32, y: i32) {
    if PANEL_SYSTEM_BLUR || native_demo(app) {
        return;
    }
    let m = panel.monitor_from_point(x as f64 + 20.0, y as f64 + 20.0).ok().flatten().or_else(|| panel.current_monitor().ok().flatten());
    let Some(m) = m else { return };
    app.state::<AppState>().backdrop.request(backdrop::Place {
        mon_x: m.position().x,
        mon_y: m.position().y,
        mon_w: m.size().width,
        mon_h: m.size().height,
        scale: m.scale_factor(),
        win_x: x,
        win_y: y,
    });
}

/// 从访达或第二次启动唤回面板。面板已在前台时避免重复展开及触发重读。
fn reopen_panel(app: &AppHandle) {
    let Some(st) = app.try_state::<AppState>() else { return };
    qa_panel_log(app, "reopen");
    if st.panel_open.load(Ordering::SeqCst) {
        if let Some(panel) = window(app, PANEL).filter(|w| w.is_visible().unwrap_or(false)) {
            if panel.is_minimized().unwrap_or(false) {
                let _ = panel.unminimize();
            }
            let _ = panel.set_focus();
            return;
        }
    }
    show_panel(app);
}

fn show_panel(app: &AppHandle) {
    let Some(panel) = window(app, PANEL) else { return };
    let st = app.state::<AppState>();
    st.panel_gen.fetch_add(1, Ordering::SeqCst);
    st.panel_open.store(true, Ordering::SeqCst);
    qa_panel_log(app, "open");
    if st.desktop().capsule_visible {
        if let Some(cap) = window(app, CAPSULE).filter(|c| !c.is_visible().unwrap_or(false)) {
            let _ = cap.show();
        }
    }
    let _ = place_panel(app);
    // 每次打开面板都再确认一次置顶（任务栏重启、换显示器等情况下系统可能把最顶层标记弄掉）
    set_pinned_inner(app, st.pinned());
    shape_panel(app, true);
    let _ = panel.show();
    if let Some(cap) = window(app, CAPSULE) {
        winfx::attach_child(&cap, &panel, st.desktop().capsule_visible && st.pinned());
    }
    let _ = panel.set_focus();
    // 窗口先以"收起"的样子出现，前端收到这个事件后播展开动画
    let open = PanelOpen { above: st.panel_above.load(Ordering::SeqCst), anchor: f64::from_bits(st.panel_anchor.load(Ordering::SeqCst)) };
    let _ = app.emit_to(PANEL, "panel-open", open);
    // 打开面板：各平台重读日志；额度 / 余额到期了就取一次
    for s in &st.services {
        s.panel_opened();
    }
    emit_ui(app);
}

/// Mac 用原生模糊时，面板展开 / 收回的外形由系统动画做（winfx::animate_panel_shape），模糊层和网页一起长开、缩回；
/// 前端这时不动外形（styles.css 的 material-vibrancy）。展开播完（弹簧 0.64s）摘掉遮罩；期间又收起就不摘。
/// 其他平台（PANEL_SYSTEM_BLUR 为假）什么都不做，外形由前端的 clip-path 动画。
fn shape_panel(app: &AppHandle, open: bool) {
    let st = app.state::<AppState>();
    if !PANEL_SYSTEM_BLUR || st.material != "vibrancy" {
        return;
    }
    let Some(panel) = window(app, PANEL) else { return };
    let above = st.panel_above.load(Ordering::SeqCst);
    let anchor = f64::from_bits(st.panel_anchor.load(Ordering::SeqCst));
    winfx::animate_panel_shape(&panel, open, above, anchor);
    if !open {
        return;
    }
    let gen = st.panel_gen.load(Ordering::SeqCst);
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        let p = panel.clone();
        // 在主线程里再核对一次：和收起的动画排在同一个队列里，不会把收回途中的遮罩摘掉
        let _ = panel.run_on_main_thread(move || {
            if handle.state::<AppState>().panel_gen.load(Ordering::SeqCst) == gen {
                winfx::clear_panel_shape(&p);
            }
        });
    });
}

/// 先通知前端播收回动画，动画播完再隐藏窗口；期间又被打开就不隐藏
fn hide_panel_inner(app: &AppHandle, source: &'static str) {
    qa_panel_log(app, format_args!("close source={source}"));
    let st = app.state::<AppState>();
    st.panel_open.store(false, Ordering::SeqCst);
    if let Ok(mut p) = st.tray_point.lock() { *p = None; }
    st.backdrop.closed();
    let gen = st.panel_gen.fetch_add(1, Ordering::SeqCst) + 1;
    shape_panel(app, false);
    if let (Some(cap), Some(panel)) = (window(app, CAPSULE), window(app, PANEL)) {
        winfx::attach_child(&cap, &panel, false);
    }
    let _ = app.emit_to(PANEL, "panel-close", ());
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PANEL_CLOSE_DELAY);
        let st = handle.state::<AppState>();
        if st.panel_gen.load(Ordering::SeqCst) == gen {
            if let Some(panel) = window(&handle, PANEL) {
                let ok = panel.hide().is_ok();
                qa_panel_log(&handle, format_args!("panel-hide ok={ok}"));
            }
        }
    });
    emit_ui(app);
}

fn toggle_panel_inner(app: &AppHandle, source: &'static str) -> bool {
    let visible = app.state::<AppState>().panel_open.load(Ordering::SeqCst);
    if visible {
        hide_panel_inner(app, source);
    } else {
        show_panel(app);
    }
    !visible
}

/// 胶囊 ↔ 圆点要换成的窗口位置和大小（物理像素），以及是不是右边不动（规则见 placement::fold_x）
fn capsule_fold_bounds(cap: &WebviewWindow, folded: bool) -> tauri::Result<(placement::Rect, bool)> {
    let scale = unit_scale(cap.scale_factor()?);
    let old = win_rect(cap)?;
    let (w, h) = if folded { ORB_SIZE } else { CAPSULE_SIZE };
    let (nw, nh) = ((w * scale).round() as i32, (h * scale).round() as i32);
    let (x, right) = placement::fold_x(old, nw, work_area(cap), scale, (CAPSULE_MARGIN * scale).round() as i32);
    // 两种高度一样（68），上下不动；以后高度不同时保持中线
    let y = old.1 + (old.3 - nh) / 2;
    Ok(((x, y, nw, nh), right))
}

fn apply_capsule_size(app: &AppHandle, folded: bool) -> tauri::Result<()> {
    let Some(cap) = window(app, CAPSULE) else { return Ok(()) };
    let ((x, y, w, h), _) = capsule_fold_bounds(&cap, folded)?;
    winfx::set_bounds(&cap, x, y, w, h)
}

/// 前端在折叠 / 展开动画开始前问一次：圆点贴右边（true）还是左边。折叠时前端先在原窗口里播完收拢动画再调 set_folded，
/// 展开时先调 set_folded 放大窗口再播展开动画；两边按同一条规则算，动画停下的位置和窗口换完尺寸后的位置一致
#[tauri::command]
fn capsule_fold_side(app: AppHandle, folded: bool) -> bool {
    window(&app, CAPSULE).and_then(|c| capsule_fold_bounds(&c, folded).ok()).map(|(_, right)| right).unwrap_or(false)
}

/// 显示器：(名字, 工作区, 缩放, 是否主屏)
fn monitor_list(w: &WebviewWindow) -> Vec<(String, placement::Rect, f64, bool)> {
    let primary = w.primary_monitor().ok().flatten().map(|m| (m.position().x, m.position().y));
    w.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let name = m.name().cloned().unwrap_or_else(|| format!("{},{}", m.position().x, m.position().y));
            let is_primary = primary == Some((m.position().x, m.position().y));
            (name, mon_area(m), m.scale_factor(), is_primary)
        })
        .collect()
}

fn capsule_rect(cap: &WebviewWindow) -> Option<placement::Rect> {
    win_rect(cap).ok()
}

/// 记下胶囊现在在哪台显示器、相对位置是多少
fn remember_capsule(app: &AppHandle) {
    let Some(cap) = window(app, CAPSULE) else { return };
    let Some(r) = capsule_rect(&cap) else { return };
    let mons = monitor_list(&cap);
    let areas: Vec<placement::Rect> = mons.iter().map(|m| m.1).collect();
    let Some(i) = placement::pick_area(r, &areas) else { return };
    let st = app.state::<AppState>();
    if let Ok(mut s) = st.settings.lock() {
        s.capsule_at.insert(mons[i].0.clone(), placement::rel_of(r, mons[i].1));
        s.capsule_mon = Some(mons[i].0.clone());
        s.capsule_pos = Some((r.0, r.1));
    }
    st.save_settings();
}

/// 拖完松手：离边近就贴边，并记下位置
fn settle_capsule(app: &AppHandle) {
    let Some(cap) = window(app, CAPSULE) else { return };
    let Some(r) = capsule_rect(&cap) else { return };
    let mons = monitor_list(&cap);
    let areas: Vec<placement::Rect> = mons.iter().map(|m| m.1).collect();
    if let Some(i) = placement::pick_area(r, &areas) {
        let scale = unit_scale(mons[i].2);
        if let Some((x, y)) = placement::snap(r, mons[i].1, scale, (CAPSULE_MARGIN * scale).round() as i32) {
            let _ = set_win_pos(&cap, x, y);
        }
    }
    remember_capsule(app);
}

/// 启动、换显示器、换缩放比例时：放回记下的那台显示器的相对位置；那台不在了就放主屏的同一相对位置
fn restore_capsule(app: &AppHandle) -> tauri::Result<()> {
    let Some(cap) = window(app, CAPSULE) else { return Ok(()) };
    let st = app.state::<AppState>();
    let s = st.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let (w, h) = if s.folded { ORB_SIZE } else { CAPSULE_SIZE };
    cap.set_size(LogicalSize::new(w, h))?;
    let mons = monitor_list(&cap);
    if mons.is_empty() {
        return Ok(());
    }
    let home = s.capsule_mon.as_ref().and_then(|k| mons.iter().position(|m| &m.0 == k));
    let i = home.or_else(|| mons.iter().position(|m| m.3)).unwrap_or(0);
    let (name, area, mon_scale, _) = &mons[i];
    let scale = &unit_scale(*mon_scale);
    let rel = s
        .capsule_at
        .get(name)
        .or_else(|| s.capsule_mon.as_ref().and_then(|k| s.capsule_at.get(k)))
        .copied()
        .or_else(|| {
            // 旧版只记了一个坐标：在哪台显示器上就换算成那台的相对位置
            let (x, y) = s.capsule_pos?;
            let sz = ((w * scale).round() as i32, (h * scale).round() as i32);
            mons.iter().find(|m| x >= m.1 .0 - 40 && y >= m.1 .1 - 40 && x < m.1 .0 + m.1 .2 && y < m.1 .1 + m.1 .3).map(|m| placement::rel_of((x, y, sz.0, sz.1), m.1))
        })
        .unwrap_or((1.0, 0.0));
    let size = ((w * scale).round() as i32, (h * scale).round() as i32);
    let (mut x, mut y) = placement::pos_from_rel(rel, size, *area);
    if let Some(p) = placement::snap((x, y, size.0, size.1), *area, *scale, (CAPSULE_MARGIN * scale).round() as i32) {
        (x, y) = p;
    }
    set_win_pos(&cap, x, y)?;
    Ok(())
}

/// 后台看两件事（每 250ms 一次，只调窗口和显示器接口，不碰磁盘）：
/// 胶囊拖完停稳（松开鼠标、300ms 没再动）就贴边、记位置；显示器或缩放比例变了就把胶囊放回记下的位置。
fn watch_capsule(app: AppHandle) {
    std::thread::spawn(move || {
        let sig = |app: &AppHandle| -> String {
            window(app, CAPSULE).map(|c| monitor_list(&c).iter().map(|m| format!("{}:{:?}:{}", m.0, m.1, m.2)).collect::<Vec<_>>().join("|")).unwrap_or_default()
        };
        let mut last_sig = sig(&app);
        let mut tick = 0u32;
        // 因为有程序全屏而被我们藏起来的胶囊（用户自己关掉的不算，全屏结束也不替他打开）
        let mut hidden_for_fullscreen = false;
        let mut hover = HoverWatch::default();
        loop {
            std::thread::sleep(Duration::from_millis(250));
            tick = tick.wrapping_add(1);
            hover.tick(&app);
            let st = app.state::<AppState>();
            if tick % 4 == 0 {
                if cfg!(target_os = "macos") { update_menu(&app); }
                hidden_for_fullscreen = follow_fullscreen(&app, hidden_for_fullscreen);
            }
            if !st.desktop().capsule_visible {
                hidden_for_fullscreen = false;
                if tick % 8 == 0 && st.panel_open.load(Ordering::SeqCst) {
                    let next = sig(&app);
                    if next != last_sig {
                        last_sig = next;
                        let _ = place_panel(&app);
                    }
                }
                continue;
            }
            let settled = st.capsule_moved.lock().map(|m| m.is_some_and(|t| t.elapsed() > Duration::from_millis(300))).unwrap_or(false);
            if settled && !mouse_down() {
                if let Ok(mut m) = st.capsule_moved.lock() {
                    *m = None;
                }
                settle_capsule(&app);
                // Mac：拖动时面板跟着胶囊整体平移、没有逐帧重摆；停稳后摆一次（上下、高度、不出屏幕）
                if cfg!(target_os = "macos") && st.panel_open.load(Ordering::SeqCst) {
                    let _ = place_panel(&app);
                }
            }
            if tick % 8 == 0 {
                let now_sig = sig(&app);
                if now_sig != last_sig {
                    last_sig = now_sig;
                    let _ = restore_capsule(&app);
                    if st.panel_open.load(Ordering::SeqCst) {
                        let _ = place_panel(&app);
                    }
                }
            }
        }
    });
}

/// 用户关掉胶囊后面板独立定位，不能再按隐藏窗口的旧坐标判断全屏。
fn fullscreen_target(capsule_visible: bool, panel_open: bool) -> Option<&'static str> {
    if capsule_visible { Some(CAPSULE) } else if panel_open { Some(PANEL) } else { None }
}

/// 返回值只表示胶囊是否因全屏让开，不能据此恢复用户自己关闭的胶囊。
fn follow_fullscreen(app: &AppHandle, hidden: bool) -> bool {
    let st = app.state::<AppState>();
    let enabled = st.desktop().capsule_visible;
    let generation = st.panel_gen.load(Ordering::SeqCst);
    let Some(target) = fullscreen_target(enabled, st.panel_open.load(Ordering::SeqCst)) else { return false };
    let hidden = enabled && hidden;
    let Some(anchor) = window(app, target) else { return hidden };
    #[cfg(target_os = "macos")]
    let on_it = fullscreen::window_on_fullscreen(&anchor).unwrap_or(hidden);
    #[cfg(not(target_os = "macos"))]
    let on_it = match (fullscreen_monitor(), win_rect(&anchor).ok()) {
        (Some(m), Some(r)) => {
            let (cx, cy) = (r.0 + r.2 / 2, r.1 + r.3 / 2);
            cx >= m.0 && cx < m.0 + m.2 && cy >= m.1 && cy < m.1 + m.3
        }
        _ => false,
    };
    if on_it == hidden { return hidden; }
    // 查询前台状态可能等待主线程，期间切换偏好或重开面板时下次重判。
    if st.desktop().capsule_visible != enabled || st.panel_gen.load(Ordering::SeqCst) != generation {
        return hidden;
    }
    if on_it {
        // 切换 Space 后系统可能已让胶囊不可见，仍需结束面板这一代。
        if st.panel_open.load(Ordering::SeqCst) {
            hide_panel_inner(app, "fullscreen");
        }
        if !enabled {
            qa_panel_log(app, "fullscreen-enter panel-only");
            return false;
        }
        let ok = anchor.hide().is_ok();
        qa_panel_log(app, format_args!("fullscreen-enter capsule-hide={ok}"));
        return ok;
    }
    // 只恢复主动让开的胶囊，不重开面板。显示失败则下次重试。
    let ok = anchor.show().is_ok();
    qa_panel_log(app, format_args!("fullscreen-exit capsule-show={ok}"));
    !ok
}

/// 前台窗口盖满了整台显示器（不算桌面、任务栏和本程序自己）：返回那台显示器的矩形（物理像素）
#[cfg(windows)]
fn fullscreen_monitor() -> Option<placement::Rect> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONULL};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowRect, GetWindowThreadProcessId};
    unsafe {
        let h = GetForegroundWindow();
        if h.is_null() || h == GetShellWindow() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        if pid == std::process::id() {
            return None;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(h, cls.as_mut_ptr(), cls.len() as i32).max(0) as usize;
        let cls = String::from_utf16_lossy(&cls[..n]);
        if matches!(cls.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return None;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut r) == 0 {
            return None;
        }
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONULL);
        if m.is_null() {
            return None;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(m, &mut mi) == 0 {
            return None;
        }
        let b = mi.rcMonitor;
        (r.left <= b.left && r.top <= b.top && r.right >= b.right && r.bottom >= b.bottom).then_some((b.left, b.top, b.right - b.left, b.bottom - b.top))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn fullscreen_monitor() -> Option<placement::Rect> {
    None
}

/// Mac：WebKit 只在 App 处于前台时追踪鼠标，胶囊所在的 App 平时不在前台（只有菜单栏图标），
/// 鼠标离开胶囊的事件常常收不到，悬停样子（露出按钮、藏起平台图标、不变淡）会一直卡着。
/// 这里按光标位置判断鼠标在不在胶囊上，变了就告诉胶囊窗口（capsule-hover 事件）。
/// 光标没动就不问窗口位置（问窗口要转到主线程），鼠标不动时什么都不做。其他平台不需要。
#[derive(Default)]
struct HoverWatch {
    #[cfg(target_os = "macos")]
    last_cursor: Option<(f64, f64)>,
    #[cfg(target_os = "macos")]
    inside: bool,
    #[cfg(target_os = "macos")]
    panel_inside: bool,
}

impl HoverWatch {
    fn tick(&mut self, app: &AppHandle) {
        #[cfg(target_os = "macos")]
        {
            let cur = cursor_point();
            if cur == self.last_cursor {
                return;
            }
            self.last_cursor = cur;
            let inside = match (cur, window(app, CAPSULE).filter(|c| c.is_visible().unwrap_or(false)).and_then(|c| capsule_rect(&c))) {
                (Some((x, y)), Some(r)) => {
                    // 窗口四周有一圈透明边（阴影用），只算胶囊本身
                    let m = CAPSULE_MARGIN;
                    x >= r.0 as f64 + m && x < (r.0 + r.2) as f64 - m && y >= r.1 as f64 + m && y < (r.1 + r.3) as f64 - m
                }
                _ => false,
            };
            if app.state::<AppState>().panel_open.load(Ordering::SeqCst) {
                if let (Some((x,y)), Some((a,b,w,h))) = (cur, window(app, PANEL).and_then(|p| win_rect(&p).ok())) {
                    let over = x >= a as f64 && x < (a+w) as f64 && y >= b as f64 && y < (b+h) as f64;
                    if over != self.panel_inside {
                        self.panel_inside = over;
                        let _ = app.emit_to(PANEL, "panel-hover", over);
                    }
                }
            }
            if inside != self.inside {
                self.inside = inside;
                let _ = app.emit_to(CAPSULE, "capsule-hover", inside);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = app;
    }
}

/// 光标位置（点，全局坐标，左上角原点；和 win_rect 在 Mac 上的单位一致）。不需要任何权限
#[cfg(target_os = "macos")]
fn cursor_point() -> Option<(f64, f64)> {
    #[repr(C)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGEventCreate(source: *const std::ffi::c_void) -> *mut std::ffi::c_void;
        fn CGEventGetLocation(event: *mut std::ffi::c_void) -> CGPoint;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const std::ffi::c_void);
    }
    unsafe {
        let e = CGEventCreate(std::ptr::null());
        if e.is_null() {
            return None;
        }
        let p = CGEventGetLocation(e);
        CFRelease(e);
        Some((p.x, p.y))
    }
}

/// 鼠标左键还按着（还在拖）
fn mouse_down() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        return (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0;
    }
    #[cfg(target_os = "macos")]
    {
        // CGEventSourceButtonState(kCGEventSourceStateCombinedSessionState = 0, kCGMouseButtonLeft = 0)
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
        }
        return unsafe { CGEventSourceButtonState(0, 0) };
    }
    #[allow(unreachable_code)]
    false
}

fn place_capsule_initial(app: &AppHandle) -> tauri::Result<()> {
    restore_capsule(app)
}

fn set_pinned_inner(app: &AppHandle, pinned: bool) {
    if let (Some(cap), Some(panel)) = (window(app, CAPSULE), window(app, PANEL)) {
        if !pinned { winfx::attach_child(&cap, &panel, false); }
        let _ = cap.set_always_on_top(pinned);
        let _ = panel.set_always_on_top(true);
    }
}

// ------------------------------------------------------------------ 命令

#[tauri::command]
fn get_snapshots(state: State<AppState>) -> Vec<PlatformSnapshot> {
    state.services.iter().map(|s| s.snapshot()).collect()
}

/// 重读某个平台的日志（platform 为空或 overview 时全部）
#[tauri::command]
fn refresh(state: State<AppState>, platform: Option<String>) {
    match platform.as_deref().and_then(|p| state.service(p)) {
        Some(s) => s.refresh(true),
        None => state.refresh_all(),
    }
}

/// 保存 DeepSeek API key 到系统凭据管理器；成功后立即查一次余额。错误信息里不带 key。
#[tauri::command]
fn save_deepseek_key(state: State<AppState>, key: String) -> Result<(), String> {
    if !consent::get().quota("ds") {
        return Err("未开启余额查询".into());
    }
    ds::balance::save_key(&key)?;
    if let Some(s) = state.service("ds") {
        s.settings_changed();
    }
    Ok(())
}

#[tauri::command]
fn clear_deepseek_key(state: State<AppState>) {
    ds::balance::clear_key();
    if let Some(s) = state.service("ds") {
        s.settings_changed();
    }
}

#[derive(Serialize)]
struct TasksData {
    tasks: Vec<common::ledger::TaskRow>,
    /// 各平台任务明细从哪天起（最早的任务开始那天）；更早只有逐日总数
    since: std::collections::HashMap<&'static str, String>,
}

/// 任务页：各平台按任务（会话）× 模型的累计
#[tauri::command]
fn get_tasks(state: State<AppState>) -> TasksData {
    let mut tasks = Vec::new();
    let mut since = std::collections::HashMap::new();
    let c = consent::get();
    let Ok(hidden) = state.settings.lock().map(|s| s.hidden_platforms.clone()) else {
        return TasksData { tasks, since };
    };
    for s in state.services.iter().filter(|s| c.usage(s.id) && !hidden.contains(s.id)) {
        let t = s.tasks();
        if let Some(first) = t.iter().map(|r| r.first_ms).filter(|&m| m > 0).min() {
            since.insert(s.id, common::days::day_key(first));
        }
        tasks.extend(t.iter().cloned());
    }
    TasksData { tasks, since }
}

/// 面板背景（壁纸模糊图 + 偏移）；还没有或读不到时为 None，前端用纯色半透明
#[tauri::command]
fn get_backdrop(state: State<AppState>) -> Option<backdrop::BackdropMsg> {
    state.backdrop.last()
}

#[tauri::command]
fn get_ui_state(app: AppHandle) -> Result<UiState, String> {
    try_ui_state(&app).ok_or_else(|| "starting".into())
}

#[tauri::command]
fn toggle_panel(app: AppHandle) -> bool {
    toggle_panel_inner(&app, "capsule")
}

#[tauri::command]
fn hide_panel(app: AppHandle, escape: Option<bool>) {
    hide_panel_inner(&app, if escape == Some(true) { "escape" } else { "button" });
}

#[tauri::command]
fn set_folded(app: AppHandle, state: State<AppState>, folded: bool) {
    if let Ok(mut s) = state.settings.lock() {
        s.folded = folded;
    }
    let _ = apply_capsule_size(&app, folded);
    if folded {
        hide_panel_inner(&app, "fold");
    }
    state.save_settings();
    emit_ui(&app);
}

#[tauri::command]
fn set_pinned(app: AppHandle, state: State<AppState>, pinned: bool) {
    if let Ok(mut s) = state.settings.lock() {
        s.pinned = Some(pinned);
    }
    set_pinned_inner(&app, pinned);
    if pinned && state.desktop().capsule_visible && state.panel_open.load(Ordering::SeqCst) {
        if let (Some(cap), Some(panel)) = (window(&app, CAPSULE), window(&app, PANEL)) {
            winfx::attach_child(&cap, &panel, true);
        }
    }
    state.save_settings();
    emit_ui(&app);
}

/// Claude 后台续期开关；打开时立即试一次（令牌已过期就续）
#[tauri::command]
fn set_claude_renew(app: AppHandle, state: State<AppState>, on: bool) {
    if let Ok(mut s) = state.settings.lock() {
        s.claude_renew = on;
    }
    state.claude_renew.store(on, Ordering::SeqCst);
    state.save_settings();
    if on {
        if let Some(s) = state.service("claude") {
            s.settings_changed();
        }
    }
    emit_setup(&app);
}

/// 设置里改外观：存下来，两个窗口跟着 ui-state 换主题
#[tauri::command]
fn set_appearance(app: AppHandle, state: State<AppState>, value: String) {
    if let Ok(mut s) = state.settings.lock() {
        s.appearance = appearance(&value).to_string();
    }
    state.save_settings();
    #[cfg(target_os = "macos")]
    apply_native_appearance(&app);
    emit_ui(&app);
}

/// Mac：按设置里的外观给胶囊和面板设系统外观（原生模糊材质跟着换深浅，见 winfx::apply_appearance）
#[cfg(target_os = "macos")]
fn apply_native_appearance(app: &AppHandle) {
    let a = appearance(&app.state::<AppState>().settings.lock().map(|s| s.appearance.clone()).unwrap_or_default());
    for label in [CAPSULE, PANEL] {
        if let Some(w) = window(app, label) {
            winfx::apply_appearance(&w, a);
        }
    }
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

// ------------------------------------------------------------------ 欢迎页、授权、开机启动、Claude 连接、更新

/// 开发版（debug）和设了 USAGE_COCKPIT_NO_AUTOSTART 的测试版：不真的写开机启动项，只记在内存里
/// （测试版和正式版同名，写了会覆盖正式版的启动项）
fn autostart_dry() -> bool {
    cfg!(debug_assertions) || std::env::var_os("USAGE_COCKPIT_NO_AUTOSTART").is_some()
}

fn autostart_on(app: &AppHandle) -> bool {
    if autostart_dry() {
        return app.state::<AppState>().autostart_mem.load(Ordering::SeqCst);
    }
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Mac：App 在 dmg 里，或者在"下载"文件夹里没移动过、被系统挪到只读随机路径（App Translocation）。
/// 这种位置不能自动更新；开机启动记下的路径推出 dmg、重启后就失效
fn app_location_unstable() -> bool {
    #[cfg(target_os = "macos")]
    if let Ok(exe) = std::env::current_exe() {
        let s = exe.to_string_lossy();
        return s.starts_with("/Volumes/") || s.contains("/AppTranslocation/");
    }
    false
}

/// Mac：开机启动项记的是开启那一刻 App 所在的路径（之前从 dmg 里打开并开启过，推出 dmg 后就失效，之后从"应用程序"打开也不会更正）。
/// 启动时如果开着开机启动、而记下的不是现在的路径，就重写一次（只改本 App 自己的启动项）
fn fix_autostart_path(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        if autostart_dry() || app_location_unstable() {
            return;
        }
        let m = app.autolaunch();
        if !m.is_enabled().unwrap_or(false) {
            return;
        }
        // 和开机启动插件一样取 .app 包的路径
        let Some(bundle) = std::env::current_exe().and_then(|e| e.canonicalize()).ok().and_then(|e| {
            let s = e.to_string_lossy().into_owned();
            s.split_once(".app/").map(|(head, _)| format!("{head}.app"))
        }) else {
            return;
        };
        let Some(plist) = dirs::home_dir().map(|h| h.join("Library/LaunchAgents").join(format!("{}.plist", app.package_info().name))) else { return };
        let Ok(text) = std::fs::read_to_string(&plist) else { return };
        if !text.contains(&bundle) {
            let _ = m.disable();
            let _ = m.enable();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// 改名前的显示名。Mac 上开机启动项按显示名记：旧版的是 ~/Library/LaunchAgents/Usage Cockpit.plist
#[cfg(target_os = "macos")]
const LEGACY_PRODUCT_NAME: &str = "Usage Cockpit";

/// 这个启动项是不是本 App 写的：启动的是某个 .app 里的 usage-cockpit（可执行文件名改名后没变）
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn is_own_launch_agent(plist: &str) -> bool {
    plist.contains(".app/Contents/MacOS/usage-cockpit</string>")
}

/// Mac：改名前开过开机启动的，旧启动项（Usage Cockpit.plist）还在、指向旧 App。新版按新名字找不到它，设置里显示"没开"，
/// 旧 App 还会在登录时被拉起来（两个版本同时跑）。启动时删掉旧启动项；当时开着，就按新名字开上，沿用用户的选择。
/// 在 dmg 里 / 被系统挪到随机路径时先不动（这时记下的路径推出 dmg 后就失效），等从"应用程序"打开再迁
fn migrate_legacy_autostart(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        if autostart_dry() || app_location_unstable() || app.package_info().name == LEGACY_PRODUCT_NAME {
            return;
        }
        let Some(old) = dirs::home_dir().map(|h| h.join("Library/LaunchAgents").join(format!("{LEGACY_PRODUCT_NAME}.plist"))) else { return };
        let Ok(text) = std::fs::read_to_string(&old) else { return };
        if !is_own_launch_agent(&text) || std::fs::remove_file(&old).is_err() {
            return;
        }
        let m = app.autolaunch();
        if !m.is_enabled().unwrap_or(false) {
            let _ = m.enable();
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

fn set_autostart_inner(app: &AppHandle, on: bool) -> Result<(), String> {
    app.state::<AppState>().autostart_mem.store(on, Ordering::SeqCst);
    if autostart_dry() {
        return Ok(());
    }
    let m = app.autolaunch();
    if on { m.enable() } else { m.disable() }.map_err(|_| "没能修改开机启动".to_string())
}

impl Settings {
    fn change_desktop(&mut self, change: desktop::Change) -> Result<(), &'static str> {
        let before = self.desktop;
        self.desktop.change(change)?;
        if before.idle_minutes != self.desktop.idle_minutes || before.panel_pinned != self.desktop.panel_pinned {
            self.idle_revision += 1;
        }
        Ok(())
    }

    fn idle_matches(&self, generation: u64, current: u64, revision: u64) -> bool {
        self.idle_revision == revision && self.desktop.can_close(generation, current)
    }

    /// 0.1.0 对未安装工具也保存 true。只有自己的账本有覆盖日期且工具仍在，才能沿用旧授权。
    /// 旧版明确关闭的权限不再提示。以后只认记录下来的确认结果。
    fn prepare_access(&mut self, legacy: bool, used: impl Fn(&str) -> bool) {
        let Some(c) = self.consent.as_mut() else {
            self.reviewed_platforms.clear();
            return;
        };
        if legacy {
            self.reviewed_platforms.clear();
            let old = Consent::welcome_defaults();
            for p in platforms::PLATFORMS.iter() {
                if old.usage(p.id) && ((!c.usage(p.id) && !c.quota(p.id)) || used(p.id)) {
                    self.reviewed_platforms.insert(p.id.into());
                }
            }
        }
        c.restrict_to(&self.reviewed_platforms, self.standalone_ds_balance);
    }

    fn set_visible(&mut self, id: &str, visible: bool) -> Result<(), String> {
        if !platforms::PLATFORMS.iter().any(|p| p.id == id) {
            return Err("未知平台".into());
        }
        if visible {
            self.hidden_platforms.remove(id);
        } else {
            self.hidden_platforms.insert(id.into());
        }
        Ok(())
    }

    fn pending(&self, installed: impl Fn(&str) -> bool) -> Vec<&'static str> {
        if self.consent.is_none() {
            return Vec::new();
        }
        platforms::PLATFORMS.iter()
            .filter(|p| !self.reviewed_platforms.contains(p.id) && installed(p.id))
            .map(|p| p.id).collect()
    }

    fn confirm(&mut self, choice: Consent, reviewed: &[String], installed: impl Fn(&str) -> bool) {
        let mut next = self.consent.clone().unwrap_or_else(|| choice.clone());
        for p in platforms::PLATFORMS.iter() {
            if !self.reviewed_platforms.contains(p.id) && reviewed.iter().any(|id| id == p.id) && installed(p.id) {
                next.copy_platform(p, &choice);
                self.reviewed_platforms.insert(p.id.into());
            }
        }
        next.restrict_to(&self.reviewed_platforms, self.standalone_ds_balance);
        self.consent = Some(next);
    }

    fn change_permission(&mut self, key: &str, choice: &Consent) -> Result<(), String> {
        let c = self.consent.as_mut().ok_or("请先完成欢迎页")?;
        c.copy_key(key, choice)?;
        if key == "dsBalance" {
            self.standalone_ds_balance = c.quota("ds");
        }
        c.restrict_to(&self.reviewed_platforms, self.standalone_ds_balance);
        Ok(())
    }
}

/// 单独保存显示偏好，不调用 save_consent，不唤醒扫描或额度刷新。
#[tauri::command]
fn set_platform_visible(app: AppHandle, state: State<AppState>, platform: String, visible: bool) -> Result<(), String> {
    state.settings.lock().map_err(|_| "设置不可用")?.set_visible(&platform, visible)?;
    state.save_settings();
    emit_ui(&app);
    update_menu(&app);
    Ok(())
}

fn setup_info(app: &AppHandle) -> Setup {
    let st = app.state::<AppState>();
    let tools = consent::detect();
    let (consent, pending_platforms) = st.settings.lock().map(|s| {
        (s.consent.clone(), s.pending(|id| tools.installed(id)))
    }).unwrap_or_default();
    Setup {
        consent,
        defaults: Consent::welcome_defaults(),
        tools,
        pending_platforms,
        autostart: autostart_on(app),
        claude_renew: st.claude_renew.load(Ordering::SeqCst),
        connect: st.connector.state(),
        version: app.package_info().version.to_string(),
        update: st.update.lock().map(|u| u.clone()).unwrap_or_default(),
    }
}

fn emit_setup(app: &AppHandle) {
    let _ = app.emit("setup", setup_info(app));
    emit_ui(app);
}

#[tauri::command]
fn get_setup(app: AppHandle) -> Result<Setup, String> {
    app.try_state::<AppState>().ok_or("starting")?;
    Ok(setup_info(&app))
}

/// 只在面板可见时检查未确认的工具，平时仅判断目录和命令是否存在。
#[tauri::command]
fn check_new_platforms(app: AppHandle, state: State<AppState>) {
    let Ok(reviewed) = state.settings.lock().map(|s| s.reviewed_platforms.clone()) else { return };
    if consent::decided() && platforms::PLATFORMS.iter().any(|p| {
        !reviewed.contains(p.id) && ((p.installed)() || (p.id == "claude" && claude::quota::program().is_some()))
    }) {
        emit_setup(&app);
    }
}

/// 欢迎页点"开始使用"、或设置里改了某一项：存下授权，各平台按新授权重新读 / 取额度
#[tauri::command]
fn save_consent(app: AppHandle, state: State<AppState>, consent: Consent, autostart: Option<bool>, reviewed: Option<Vec<String>>, change: Option<String>) -> Result<(), String> {
    let first = !consent::decided();
    let old = consent::get();
    let reviewed = reviewed.unwrap_or_default();
    let tools = (!reviewed.is_empty()).then(consent::detect);
    let consent = {
        let mut s = state.settings.lock().map_err(|_| "设置不可用")?;
        // 新用户第一次点"开始使用"：Claude 后台续期默认打开（登录令牌约 8 小时过期，不常用命令行的人额度会一直旧）
        if first {
            s.claude_renew = true;
            state.claude_renew.store(true, Ordering::SeqCst);
        }
        if let Some(key) = change {
            s.change_permission(&key, &consent)?;
        } else {
            s.confirm(consent, &reviewed, |id| tools.as_ref().is_some_and(|t| t.installed(id)));
        }
        consent::set(s.consent.clone());
        s.consent.clone().ok_or("未保存授权")?
    };
    state.save_settings();
    let mut err = None;
    if let Some(on) = autostart {
        err = set_autostart_inner(&app, on).err();
    }
    for s in &state.services {
        if first || consent.changed(&old, s.id) {
            s.reapply(&app);
            s.settings_changed();
        }
    }
    if consent.updates && first {
        schedule_update_check(&app, Duration::from_secs(20));
    }
    emit_setup(&app);
    err.map_or(Ok(()), Err)
}

#[tauri::command]
fn set_autostart(app: AppHandle, on: bool) -> Result<(), String> {
    let r = set_autostart_inner(&app, on);
    emit_setup(&app);
    r
}

/// 一键连接 Claude：后台跑 `claude auth login`，用户在浏览器里点同意；成功后立即查一次额度
#[tauri::command]
fn claude_connect(app: AppHandle, state: State<AppState>) -> &'static str {
    let handle = app.clone();
    let notify: Arc<dyn Fn(&'static str) + Send + Sync> = Arc::new(move |s| {
        if s == "done" {
            if let Some(svc) = handle.state::<AppState>().service("claude") {
                svc.settings_changed();
            }
        }
        emit_setup(&handle);
    });
    let s = state.connector.start(notify);
    emit_setup(&app);
    s
}

#[tauri::command]
fn claude_connect_cancel(app: AppHandle, state: State<AppState>) {
    state.connector.cancel();
    emit_setup(&app);
}

#[tauri::command]
fn claude_reopen_browser(state: State<AppState>) -> bool {
    state.connector.reopen_browser()
}

/// 检查更新（只在同意了"检查更新"时；开发版不查）。有新版本就记下来，设置页显示"更新"
fn schedule_update_check(app: &AppHandle, delay: Duration) {
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio_sleep(delay).await;
        check_update(&app, false).await;
    });
}

async fn tokio_sleep(d: Duration) {
    let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(d)).await;
}

/// 查一次的时限：GitHub 连不上时不能一直挂着（自动检查挂住的话，后面每 12 小时的那次也不会再查）
const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// 下载安装包的总时限（十几 MB，慢网也够）：断流时不会永远停在"正在更新"
const UPDATE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// 手动检查的结果（已是最新 / 暂时无法检查）显示多久后收起
const UPDATE_NOTE: Duration = Duration::from_secs(6);

/// 向发版仓库查一次。Err = 没查成（断网、超时、被限流、还没有 Release 时的 404）
async fn fetch_update(app: &AppHandle) -> Result<Option<tauri_plugin_updater::Update>, ()> {
    let updater = app.updater_builder().timeout(UPDATE_CHECK_TIMEOUT).build().map_err(|_| ())?;
    updater.check().await.map_err(|_| ())
}

/// 查完之后设置页显示什么。manual = 用户点的"检查"；blocked = App 在装不上更新的位置（dmg 里 / 被系统挪到随机路径）
fn update_after_check(found: Result<Option<String>, ()>, manual: bool, blocked: bool, prev: &UpdateState) -> UpdateState {
    match found {
        // 装不上时提示先移到"应用程序"，不给一个注定失败的"更新"按钮
        Ok(Some(v)) => UpdateState { state: if blocked { "move" } else { "available" }, version: Some(v) },
        Ok(None) => UpdateState { state: if manual { "latest" } else { "idle" }, version: None },
        // 没查成：手动的说一声；自动的不出声，之前查到的新版本也留着
        Err(()) if manual => UpdateState { state: "unreachable", version: None },
        Err(()) => prev.clone(),
    }
}

/// manual = false：后台自动查，只在同意了"检查更新"时查，失败不出声。
/// manual = true：设置页点的"检查"，开关关着也查这一次，结果用状态词告诉用户
async fn check_update(app: &AppHandle, manual: bool) {
    if !manual && !consent::get().updates {
        return;
    }
    if manual {
        {
            let st = app.state::<AppState>();
            let Ok(mut u) = st.update.lock() else { return };
            if matches!(u.state, "checking" | "downloading") {
                return;
            }
            *u = UpdateState { state: "checking", version: None };
        }
        emit_setup(app);
    }
    let found = fetch_update(app).await.map(|u| u.map(|u| u.version.clone()));
    let blocked = app_location_unstable();
    let note = {
        let st = app.state::<AppState>();
        let Ok(mut u) = st.update.lock() else { return };
        if u.state == "downloading" {
            return;
        }
        let next = update_after_check(found, manual, blocked, &u);
        *u = next;
        matches!(u.state, "latest" | "unreachable").then_some(u.state)
    };
    emit_setup(app);
    // "已是最新 / 暂时无法检查"只留几秒，之后回到平时的样子
    if let Some(shown) = note {
        tokio_sleep(UPDATE_NOTE).await;
        {
            let st = app.state::<AppState>();
            let Ok(mut u) = st.update.lock() else { return };
            if u.state != shown {
                return;
            }
            *u = UpdateState { state: "idle", version: None };
        }
        emit_setup(app);
    }
}

/// 设置页的"检查"：现在查一次
#[tauri::command]
async fn check_update_now(app: AppHandle) {
    check_update(&app, true).await;
}

/// 每 12 小时查一次（启动后 1 分钟先查一次）。按墙钟算：Mac 睡眠期间 sleep 不计时，
/// 直接睡 12 小时的话合盖过夜的笔记本可能好几天都不查；改成每 10 分钟看一眼离上次查过了多久
fn update_loop(app: &AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        const EVERY: Duration = Duration::from_secs(12 * 3600);
        tokio_sleep(Duration::from_secs(60)).await;
        let mut last = std::time::SystemTime::now();
        check_update(&app, false).await;
        loop {
            tokio_sleep(Duration::from_secs(600)).await;
            // 时钟被往回拨（出错）也当作该查了
            if std::time::SystemTime::now().duration_since(last).map_or(true, |d| d >= EVERY) {
                last = std::time::SystemTime::now();
                check_update(&app, false).await;
            }
        }
    });
}

/// 下载并安装新版本，装好后重启（Windows 上安装程序接管，App 自己退出）
#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let set = |s: &'static str| {
        if let Ok(mut u) = app.state::<AppState>().update.lock() {
            u.state = s;
        }
        emit_setup(&app);
    };
    if app_location_unstable() {
        set("move");
        return Err("先把 App 移到“应用程序”文件夹".into());
    }
    // 点了"更新"才查不到（断网等）：按钮变成"重试更新"，不弹错
    let Ok(update) = fetch_update(&app).await else {
        set("failed");
        return Err("检查更新失败".into());
    };
    let Some(mut update) = update else {
        set("idle");
        return Ok(());
    };
    update.timeout = Some(UPDATE_DOWNLOAD_TIMEOUT);
    set("downloading");
    if update.download_and_install(|_, _| {}, || {}).await.is_err() {
        set("failed");
        return Err("下载或安装失败".into());
    }
    app.restart();
}

// ------------------------------------------------------------------ 启动

/// 设置文件不存在、读不出或解析失败：None
fn load_settings(path: &PathBuf) -> Option<Settings> {
    fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok())
}

/// M4 之前就在用的老用户（读到了设置文件、但没有授权和版本号）：之前用过的各项视为已同意，不弹欢迎页。
/// 设置文件不存在、读不出或坏了（from_file = false）一律按新装处理、弹欢迎页，哪怕目录里有账本。
/// 返回是否做了这次升级（要存一次设置）。
fn migrate_settings(settings: &mut Settings, from_file: bool) -> bool {
    let upgraded = from_file && settings.consent.is_none() && settings.schema < FIRST_CONSENT_SCHEMA;
    if upgraded {
        settings.consent = Some(Consent::upgraded());
    }
    if !matches!(settings.desktop.idle_minutes, 0 | 1 | 5) { settings.desktop.idle_minutes = 1; }
    settings.schema = SETTINGS_SCHEMA;
    upgraded
}


#[derive(Default)]
struct MenuSelection {
    platform: String,
    alternate: bool,
    sample: Option<u8>,
    last: Option<u8>,
}

impl MenuSelection {
    fn select(&mut self, panel: bool, platform: String, alternate: bool, sample: Option<u8>, other: Option<u8>) {
        // 胶囊隐藏后面板接管。只保留仍有效的手选档位，每次都取当前读数。
        let keep = panel && self.platform == platform && self.alternate
            && sample.is_some() && other.is_some();
        self.platform = platform;
        self.alternate = keep || (!panel && alternate && sample.is_some());
        self.sample = if keep { other } else { sample };
    }
}

fn update_menu(app: &AppHandle) {
    if !cfg!(target_os = "macos") { return; }
    let st = app.state::<AppState>();
    let (id, alternate, sample, last) = match st.menu.lock() {
        Ok(m) => (m.platform.clone(), m.alternate, m.sample, m.last),
        Err(_) => return,
    };
    let enabled = st.settings.lock().is_ok_and(|s| s.desktop.menu_percent && !s.hidden_platforms.contains(&id));
    let pct = if !enabled { None }
        else if native_demo(app) { sample.filter(|v| *v <= 100) }
        else if matches!(id.as_str(), "zcode" | "minimax") { plans::menu_remaining(&id, alternate, now_ms()) }
        else if consent::get().quota(&id) && consent::get().usage(&id) {
            st.service(&id).and_then(|s| s.menu_remaining(alternate, now_ms()))
        } else { None };
    if pct == last { return; }
    let Some(tray) = app.tray_by_id("main") else { return };
    // tray-icon 在 macOS 上忽略 None，必须显式写空标题。调用主线程之前释放所有锁。
    if tray.set_title(Some(pct.map(|v| format!("{v}%")).unwrap_or_default())).is_ok() {
        if let Ok(mut m) = st.menu.lock() { m.last = pct; }
    }
}

#[tauri::command]
fn set_menu_selection(app: AppHandle, window: WebviewWindow, platform: String, alternate: bool,
    sample: Option<u8>, alternate_sample: Option<u8>) {
    if !cfg!(target_os = "macos") { return; }
    let Some(st) = app.try_state::<AppState>() else { return };
    let owner = if st.desktop().capsule_visible { CAPSULE } else { PANEL };
    if window.label() != owner { return; }
    if let Ok(mut m) = st.menu.lock() {
        m.select(owner == PANEL, platform, alternate, sample, alternate_sample);
    }
    update_menu(&app);
}

#[tauri::command]
fn close_idle_panel(app: AppHandle, state: State<AppState>, generation: u64, revision: u64) {
    let accept = state.panel_open.load(Ordering::SeqCst)
        && state.settings.lock().is_ok_and(|s| s.idle_matches(generation, state.panel_gen.load(Ordering::SeqCst), revision))
        && consent::decided() && state.connector.state() != "waiting"
        && state.update.lock().is_ok_and(|u| u.state != "downloading");
    qa_panel_log(&app, format_args!("idle-request incoming={generation} revision={revision} accept={accept}"));
    if accept {
        hide_panel_inner(&app, "idle");
    }
}

#[tauri::command]
fn set_desktop(app: AppHandle, state: State<AppState>, change: desktop::Change) -> Result<(), String> {
    let (before, after) = {
        let mut s = state.settings.lock().map_err(|_| "设置不可用")?;
        let before = s.desktop;
        s.change_desktop(change)?;
        qa_panel_log(&app, format_args!("settings minutes={} pinned={} capsule={} revision={}",
            s.desktop.idle_minutes, s.desktop.panel_pinned, s.desktop.capsule_visible, s.idle_revision));
        (before, s.desktop)
    };
    if before.capsule_visible != after.capsule_visible {
        if let (Some(cap), Some(panel)) = (window(&app, CAPSULE), window(&app, PANEL)) {
            let open = state.panel_open.load(Ordering::SeqCst);
            if !after.capsule_visible {
                winfx::attach_child(&cap, &panel, false);
                let _ = cap.hide();
            } else {
                let _ = restore_capsule(&app);
                let _ = cap.show();
                set_pinned_inner(&app, state.pinned());
                if open {
                    let _ = place_panel(&app);
                    winfx::attach_child(&cap, &panel, state.pinned());
                }
            }
        }
    }
    state.save_settings();
    emit_ui(&app);
    update_menu(&app);
    Ok(())
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "显示 / 隐藏面板", true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "立即扫描", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", if native_demo(app.handle()) { "退出 FullBar QA" } else { "退出" }, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&toggle, &refresh, &sep, &quit])?;
    let mut builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .tooltip(if native_demo(app.handle()) { "FullBar QA" } else { "FullBar" })
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "toggle" => {
                toggle_panel_inner(app, "tray-menu");
            }
            "refresh" => app.state::<AppState>().refresh_all(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button, button_state, position, .. } = e {
                let app = tray.app_handle();
                #[cfg(target_os = "macos")]
                let point = cursor_point();
                #[cfg(not(target_os = "macos"))]
                let point = Some((position.x, position.y));
                let _ = position;
                if button == MouseButton::Left && button_state == MouseButtonState::Up {
                    let st = app.state::<AppState>();
                    if !st.panel_open.load(Ordering::SeqCst) && !st.desktop().capsule_visible {
                        if let Ok(mut p) = st.tray_point.lock() { *p = point; }
                    }
                    toggle_panel_inner(app, "tray-left");
                }
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    // Mac：菜单栏用单色模板图（icons/tray-template.svg 渲染的 36px PNG，显示为 18 点高），系统按菜单栏深浅自动填色
    #[cfg(target_os = "macos")]
    {
        builder = builder.icon(tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?).icon_as_template(true);
    }
    builder.build(app)?;
    Ok(())
}

fn start_services(app: &AppHandle, data_dir: &std::path::Path, claude_renew: Arc<AtomicBool>, settings: &mut Settings, legacy: bool) -> Vec<Arc<Service>> {
    let now = now_ms();
    // 先只加载 FullBar 自己的账本。迁移完成前不启动扫描线程、不读取额度或余额。
    let readers: Vec<_> = platforms::PLATFORMS.iter().map(|p| {
        let source = (p.create)(data_dir.join(p.ledger()), claude_renew.clone());
        assert_eq!(source.id(), p.id);
        (p, source)
    }).collect();
    if legacy && settings.consent.as_ref().is_some_and(|c| c.quota("ds")) {
        settings.standalone_ds_balance = readers.iter().any(|(p, source)| {
            p.id == "ds" && source.snapshot("starting", None, 0, now).quota_observed_ms.is_some()
        });
    }
    settings.prepare_access(legacy, |id| readers.iter().any(|(p, source)| {
        p.id == id && (p.installed)() && source.snapshot("starting", None, 0, now).coverage_start.is_some()
    }));
    consent::set(settings.consent.clone());
    readers.into_iter().map(|(p, mut source)| {
        if settings.consent.as_ref().is_some_and(|c| c.quota(p.id)) {
            source.quota_enabled_at_start();
        }
        let initial = source.snapshot("starting", None, 0, now);
        Service::start(app.clone(), source, initial)
    }).collect()
}

// 只有独立应用标识的调试构建可以运行原生示例。真实应用不接受示例目录。
fn native_demo(app: &AppHandle) -> bool {
    cfg!(debug_assertions) && app.config().identifier == "app.fullbar.qa"
}

// 仅独立调试应用记录固定事件和数值，路径跟随本次隔离数据目录。
fn qa_panel_log(app: &AppHandle, event: impl std::fmt::Display) {
    if !native_demo(app) { return; }
    use std::io::Write;
    let Some(st) = app.try_state::<AppState>() else { return };
    let path = st.settings_path.with_file_name("panel-events.log");
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let generation = st.panel_gen.load(Ordering::SeqCst);
        let _ = file.write_all(format!("{} gen={generation} {event}\n", now_ms()).as_bytes());
    }
}

#[cfg(debug_assertions)]
fn watch_qa_idle(app: &AppHandle) {
    use tauri::Listener;
    let handle = app.clone();
    app.listen("qa-idle", move |event| {
        let Ok((at, window, revision, delay, reason, armed)) =
            serde_json::from_str::<(u64, u64, u64, u64, &str, bool)>(event.payload()) else { return };
        if matches!(reason, "start" | "stop" | "due" | "enter" | "leave" | "focusin" | "focusout"
            | "keydown" | "wheel" | "scroll" | "pointerdown") {
            qa_panel_log(&handle, format_args!(
                "timer at={at} window={window} revision={revision} delay={delay} reason={reason} armed={armed}"));
        }
    });
}

fn commands() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        get_snapshots,
        get_tasks,
        get_backdrop,
        refresh,
        save_deepseek_key,
        plans::plan_usage,
        plans::plan_readings,
        clear_deepseek_key,
        get_ui_state,
        toggle_panel,
        hide_panel,
        set_folded,
        capsule_fold_side,
        set_pinned,
        set_desktop,
        set_menu_selection,
        close_idle_panel,
        set_claude_renew,
        set_appearance,
        set_platform_visible,
        check_new_platforms,
        quit_app,
        get_setup,
        save_consent,
        set_autostart,
        claude_connect,
        claude_connect_cancel,
        claude_reopen_browser,
        check_update_now,
        install_update
    ]
}

pub fn run() {
    let handle_command = commands();
    let context = tauri::generate_context!();
    let qa = cfg!(debug_assertions) && context.config().identifier == "app.fullbar.qa";
    if std::env::var_os("FULLBAR_QA_DIR").is_some() != qa {
        eprintln!("FullBar QA configuration mismatch");
        return;
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            reopen_panel(app);
        }))
        // 开机启动：Windows 写当前用户的 Run 注册表项，Mac 装一个 LaunchAgent；只在用户勾选后才写
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            // Mac：只在菜单栏有图标，不占程序坞、不出现在 ⌘Tab 里
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let demo = native_demo(app.handle());
            let data_dir = if demo {
                std::env::var_os("FULLBAR_QA_DIR").map(PathBuf::from)
                    .filter(|p| p.is_absolute() && p.ends_with("native-qa/data")).ok_or("Invalid QA folder")?
            } else {
                let dir = app.path().app_data_dir()?;
                consent::migrate_legacy_dir(&dir);
                dir
            };
            let settings_path = data_dir.join("settings.json");
            let loaded = load_settings(&settings_path);
            let from_file = loaded.is_some();
            let mut settings = loaded.unwrap_or_default();
            // M4 之前就在用的老用户：之前用过的各项视为已同意，不弹欢迎页
            let legacy = settings.schema < 5;
            let upgraded = migrate_settings(&mut settings, from_file) || (legacy && settings.consent.is_some());
            let needs_welcome = demo || settings.consent.is_none();
            let claude_renew = Arc::new(AtomicBool::new(settings.claude_renew));
            let emitter = app.handle().clone();
            let backdrop = backdrop::Backdrop::start(data_dir.join("backdrop"), move |m| {
                let _ = emitter.emit_to(PANEL, "backdrop", m);
            });
            let services = if demo {
                consent::set(Some(Consent::default()));
                Vec::new()
            } else { start_services(app.handle(), &data_dir, claude_renew.clone(), &mut settings, legacy) };
            let material = window(app.handle(), PANEL)
                .filter(|_| PANEL_SYSTEM_BLUR)
                .map(|p| winfx::apply_panel_material(&p))
                .unwrap_or("none")
                .to_string();
            let pinned = settings.pinned.unwrap_or(true);
            app.manage(AppState {
                services,
                settings: Mutex::new(settings),
                settings_path,
                material,
                last_settings_save: Mutex::new(None),
                save_failed: AtomicBool::new(false),
                panel_open: AtomicBool::new(false),
                panel_above: AtomicBool::new(false),
                panel_gen: AtomicU64::new(0),
                claude_renew,
                backdrop,
                capsule_moved: Mutex::new(None),
                panel_anchor: AtomicU64::new(0f64.to_bits()),
                tray_point: Mutex::new(None),
                menu: Mutex::new(MenuSelection::default()),
                connector: Arc::new(claude::connect::Connector::default()),
                autostart_mem: AtomicBool::new(false),
                update: Mutex::new(UpdateState { state: "idle", version: None }),
            });
            #[cfg(debug_assertions)]
            if demo { watch_qa_idle(app.handle()); }
            if upgraded {
                app.state::<AppState>().save_settings();
            }
            #[cfg(target_os = "macos")]
            apply_native_appearance(app.handle());
            set_pinned_inner(app.handle(), pinned);
            let _ = place_capsule_initial(app.handle());
            if let Some(cap) = window(app.handle(), CAPSULE) {
                // Mac：胶囊和面板在每个桌面（Space）都在，切桌面不会把它们留在别的桌面
                #[cfg(target_os = "macos")]
                {
                    let _ = cap.set_visible_on_all_workspaces(true);
                    if let Some(p) = window(app.handle(), PANEL) {
                        let _ = p.set_visible_on_all_workspaces(true);
                    }
                }
                if app.state::<AppState>().desktop().capsule_visible { cap.show()?; }
            }
            build_tray(app)?;
            watch_capsule(app.handle().clone());
            if !demo {
                update_loop(app.handle());
                migrate_legacy_autostart(app.handle());
                fix_autostart_path(app.handle());
            }
            // 前端可能在 manage 之前就来要过界面状态（那时取不到）：这里再推一次
            emit_ui(app.handle());
            // 第一次启动：直接打开面板显示欢迎页
            if needs_welcome {
                show_panel(app.handle());
            }
            Ok(())
        })
        .on_window_event(|w, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if w.label() == PANEL {
                    hide_panel_inner(w.app_handle(), "window");
                } else {
                    let _ = w.hide();
                    emit_ui(w.app_handle());
                }
            }
            WindowEvent::Moved(p) if w.label() == CAPSULE => {
                let app = w.app_handle();
                // 启动时 WebView2 初始化会处理窗口消息，移动事件可能早于 setup 里的 manage：那时还没有状态，跳过
                // （用 state() 会 panic，而窗口过程里的 panic 不能展开，整个进程直接终止）
                let Some(st) = app.try_state::<AppState>() else { return };
                if !st.desktop().capsule_visible { return; }
                if let Ok(mut s) = st.settings.lock() {
                    s.capsule_pos = Some((p.x, p.y));
                }
                // 停稳以后由 watch_capsule 贴边、按显示器记位置
                if let Ok(mut m) = st.capsule_moved.lock() {
                    *m = Some(Instant::now());
                }
                // Mac 上面板开着时是胶囊的子窗口，由系统带着走（winfx::attach_child），停稳后在 watch_capsule 里再摆
                if st.panel_open.load(Ordering::SeqCst) && !cfg!(target_os = "macos") {
                    let _ = place_panel(app);
                }
            }
            _ => {}
        })
        .invoke_handler(move |invoke| {
            if qa && !matches!(invoke.message.command(),
                "get_ui_state" | "toggle_panel" | "hide_panel" | "set_folded" | "capsule_fold_side" | "set_pinned"
                | "set_desktop" | "set_menu_selection" | "close_idle_panel" | "set_appearance" | "set_platform_visible"
                | "quit_app" | "get_backdrop") {
                invoke.resolver.reject("Disabled in FullBar QA");
                return true;
            }
            handle_command(invoke)
        })
        .build(context)
        .expect("failed to build FullBar");
    app.run(|app, event| {
        match event {
            RunEvent::Exit => {
                if let Some(st) = app.try_state::<AppState>() {
                    st.save_settings();
                }
            }
            // Mac：App 已经在运行，又从"应用程序"、Spotlight 或程序坞打开一次。只有菜单栏图标的 App 平时没有窗口可"切回来"，
            // 菜单栏图标被刘海挡住时仍能打开面板，沿用胶囊的显示偏好。
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => reopen_panel(app),
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_capsule_keeps_only_live_alternate_menu_readings() {
        for (id, main, other) in [("zcode", 48, 63), ("minimax", 81, 92)] {
            let mut m = MenuSelection::default();
            m.select(false, id.into(), true, Some(other), None);
            m.select(true, id.into(), false, Some(main), Some(other));
            assert_eq!((m.alternate, m.sample), (true, Some(other)));
            m.select(true, id.into(), false, Some(main), Some(other - 1));
            assert_eq!(m.sample, Some(other - 1));
            m.select(true, id.into(), false, None, None);
            assert_eq!((m.alternate, m.sample), (false, None));
            m.select(true, id.into(), false, Some(main), Some(other));
            assert_eq!((m.alternate, m.sample), (false, Some(main)));
            m.select(false, id.into(), true, Some(other), None);
            m.select(true, id.into(), false, Some(main), None);
            assert_eq!((m.alternate, m.sample), (false, Some(main)));
            m.select(false, id.into(), true, Some(other), None);
            m.select(true, "codex".into(), false, Some(0), Some(70));
            assert_eq!((m.alternate, m.sample), (false, Some(0)));
        }
    }

    #[test]
    fn fullscreen_uses_the_visible_window_and_skips_two_closed_windows() {
        assert_eq!(fullscreen_target(true, true), Some(CAPSULE));
        assert_eq!(fullscreen_target(true, false), Some(CAPSULE));
        assert_eq!(fullscreen_target(false, true), Some(PANEL));
        assert_eq!(fullscreen_target(false, false), None);
    }

    #[test]
    fn late_idle_request_cannot_close_after_changing_the_delay_or_pinning() {
        use desktop::Change::*;
        let mut s = Settings::default();
        let first = s.idle_revision;
        assert!(s.idle_matches(3, 3, first));
        s.change_desktop(IdleMinutes(5)).unwrap();
        assert!(!s.idle_matches(3, 3, first));
        let five = s.idle_revision;
        assert!(s.idle_matches(3, 3, five));
        assert!(!s.idle_matches(1, 3, five));
        s.change_desktop(IdleMinutes(5)).unwrap();
        s.change_desktop(CapsuleVisible(false)).unwrap();
        s.change_desktop(MenuPercent(false)).unwrap();
        assert!(s.idle_matches(3, 3, five));
        s.change_desktop(IdleMinutes(1)).unwrap();
        assert!(!s.idle_matches(3, 3, first));
        let one = s.idle_revision;
        s.change_desktop(PanelPinned(true)).unwrap();
        assert!(!s.idle_matches(3, 3, s.idle_revision));
        s.change_desktop(PanelPinned(false)).unwrap();
        assert!(!s.idle_matches(3, 3, one));
        assert!(s.idle_matches(3, 3, s.idle_revision));
        assert!(serde_json::to_value(s).unwrap().get("idle_revision").is_none());
    }

    #[test]
    fn update_check_result_maps_to_settings_state() {
        let idle = UpdateState { state: "idle", version: None };
        let had = UpdateState { state: "available", version: Some("0.2.0".into()) };
        let st = |found, manual, blocked, prev: &UpdateState| {
            let u = update_after_check(found, manual, blocked, prev);
            (u.state, u.version)
        };
        // 有新版本：手动、自动都给"更新"；App 在装不上的位置时改成提示先挪位置
        assert_eq!(st(Ok(Some("0.2.0".into())), false, false, &idle), ("available", Some("0.2.0".into())));
        assert_eq!(st(Ok(Some("0.2.0".into())), true, true, &idle), ("move", Some("0.2.0".into())));
        // 没有新版本：手动的说"已是最新"，自动的不出声
        assert_eq!(st(Ok(None), true, false, &idle), ("latest", None));
        assert_eq!(st(Ok(None), false, false, &had), ("idle", None));
        // 没查成：手动的说一声；自动的不出声，之前查到的新版本留着
        assert_eq!(st(Err(()), true, false, &idle), ("unreachable", None));
        assert_eq!(st(Err(()), false, false, &had), ("available", Some("0.2.0".into())));
        assert_eq!(st(Err(()), false, false, &idle), ("idle", None));
    }

    #[test]
    fn old_install_skips_welcome_new_install_keeps_it() {
        // 老用户：M3 写的设置文件（没有 consent、没有 schema）
        let d = tempfile::tempdir().unwrap();
        let old = r#"{"capsule_pos":[1,2],"capsule_at":{},"capsule_mon":null,"folded":false,"pinned":true,"claude_renew":false}"#;
        fs::write(d.path().join("settings.json"), old).unwrap();
        let mut s = load_settings(&d.path().join("settings.json")).unwrap();
        assert!(migrate_settings(&mut s, true));
        let c = s.consent.clone().unwrap();
        assert!(c.usage("codex") && c.quota("claude") && c.quota("ds") && !c.ds_harness_key);
        assert!(!s.claude_renew, "老用户的续期开关保持原样");
        assert_eq!(appearance(&s.appearance), "system", "旧设置文件没有外观字段：跟随系统");
        assert_eq!((appearance("light"), appearance("dark"), appearance("auto")), ("light", "dark", "system"));

        // 新用户：没点"开始使用"就退出过（设置文件已写、带 schema）→ 下次仍显示欢迎页
        let d2 = tempfile::tempdir().unwrap();
        let mut fresh = Settings::default();
        assert!(!migrate_settings(&mut fresh, false));
        fs::write(d2.path().join("settings.json"), serde_json::to_vec(&fresh).unwrap()).unwrap();
        let mut again = load_settings(&d2.path().join("settings.json")).unwrap();
        assert!(!migrate_settings(&mut again, true));
        assert!(again.consent.is_none());
    }

    #[test]
    fn schema_four_without_consent_still_needs_welcome() {
        let mut s: Settings = serde_json::from_str(r#"{"schema":4,"folded":false,"consent":null}"#).unwrap();
        assert!(!migrate_settings(&mut s, true));
        assert!(s.consent.is_none());
    }

    #[test]
    fn v010_settings_round_trip_preserves_choices() {
        let old = serde_json::json!({
            "schema": 4, "pinned": false, "folded": true, "appearance": "light",
            "capsule_pos": [110, 205], "claude_renew": true,
            "consent": {
                "codex": false, "claude": true, "claudeQuota": false, "agy": false,
                "agyQuota": true, "ds": true, "dsBalance": false, "dsHarnessKey": false, "updates": false
            }
        });
        let mut s: Settings = serde_json::from_value(old.clone()).unwrap();
        assert!(!migrate_settings(&mut s, true));
        s.prepare_access(true, |_| true);
        let saved = serde_json::to_value(&s).unwrap();
        for (key, value) in old.as_object().unwrap() {
            if key == "schema" {
                assert_eq!(saved[key], SETTINGS_SCHEMA);
                continue;
            }
            if key == "consent" {
                for (grant, choice) in value.as_object().unwrap() {
                    assert_eq!(saved[key][grant], *choice, "{grant}");
                }
                assert_eq!(saved[key]["grok"], false);
                assert_eq!(s.pending(|id| id == "grok"), ["grok"]);
                continue;
            }
            assert_eq!(&saved[key], value, "{key}");
        }
        let c = serde_json::from_value::<Settings>(saved).unwrap().consent.unwrap();
        assert!(!c.usage("codex") && !c.quota("codex"));
        assert!(c.usage("claude") && !c.quota("claude"));
        assert!(!c.usage("agy") && c.quota("agy"));
        assert!(c.usage("ds") && !c.quota("ds") && !c.ds_harness_key && !c.updates);
    }

    #[test]
    fn hiding_platforms_persists_without_touching_consent() {
        let mut s = Settings::default();
        s.confirm(Consent::welcome_defaults(), &["codex".into(), "ds".into()], |_| true);
        let before = s.consent.clone();
        assert!(s.hidden_platforms.is_empty());
        for p in platforms::PLATFORMS.iter() {
            s.set_visible(p.id, false).unwrap();
        }
        assert!(s.set_visible("unknown", false).is_err());
        let mut again: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        again.prepare_access(false, |_| panic!("must not rescan old grants"));
        assert_eq!(again.hidden_platforms.len(), platforms::PLATFORMS.len());
        assert_eq!(again.consent, before);
        assert!(again.consent.as_ref().unwrap().usage("codex"));
        again.set_visible("claude", true).unwrap();
        assert!(!again.consent.as_ref().unwrap().usage("claude"));
        assert!(again.hidden_platforms.contains("codex"));
    }

    #[test]
    fn settings_round_trip_includes_visibility_and_rejects_stale_grants() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut s = Settings { schema: SETTINGS_SCHEMA, ..Default::default() };
        s.confirm(Consent::welcome_defaults(), &["claude".into()], |_| true);
        let stale = Consent::welcome_defaults();
        s.change_permission("claudeQuota", &Consent::default()).unwrap();
        s.confirm(stale.clone(), &["codex".into(), "claude".into()], |_| true);
        s.change_permission("updates", &stale).unwrap();
        s.set_visible("codex", false).unwrap();
        write_settings(&path, &s).unwrap();
        let mut again = load_settings(&path).unwrap();
        again.prepare_access(false, |_| false);
        assert!(again.hidden_platforms.contains("codex"));
        let c = again.consent.as_ref().unwrap();
        assert!(c.usage("codex") && c.usage("claude") && !c.quota("claude"));
        assert!(write_settings(&path.join("not-a-dir"), &s).is_err());
    }

    #[test]
    fn standalone_balance_does_not_grant_future_harness_access() {
        let mut s = Settings::default();
        s.confirm(Consent::welcome_defaults(), &[], |_| false);
        s.change_permission("dsBalance", &Consent::welcome_defaults()).unwrap();
        s.prepare_access(false, |_| false);
        let c = s.consent.as_ref().unwrap();
        assert!(c.quota("ds") && !c.usage("ds") && !c.ds_harness_key);
        assert_eq!(s.pending(|id| id == "ds"), ["ds"]);
        s.change_permission("dsBalance", &Consent::default()).unwrap();
        assert!(!s.consent.as_ref().unwrap().quota("ds"));
    }

    #[test]
    fn reactivating_balance_does_not_restore_a_dormant_harness_key_grant() {
        let mut s: Settings = serde_json::from_str(
            r#"{"schema":4,"folded":false,"consent":{"ds":false,"dsBalance":false,"dsHarnessKey":true}}"#
        ).unwrap();
        s.prepare_access(true, |_| false);
        s.change_permission("dsBalance", &Consent::welcome_defaults()).unwrap();
        let c = s.consent.unwrap();
        assert!(c.quota("ds") && !c.usage("ds") && !c.ds_harness_key);
    }

    #[test]
    fn legacy_presets_do_not_authorize_an_unseen_tool() {
        let mut s = Settings { schema: 4, consent: Some(Consent::welcome_defaults()), ..Default::default() };
        migrate_settings(&mut s, true);
        s.prepare_access(true, |id| id == "codex");
        assert!(s.consent.as_ref().unwrap().usage("codex"));
        let unconfirmed = s.consent.as_ref().unwrap();
        assert!(!unconfirmed.usage("ds") && !unconfirmed.quota("ds") && !unconfirmed.ds_harness_key);
        assert!(!unconfirmed.usage("claude") && !unconfirmed.quota("claude"));
        assert_eq!(s.pending(|id| id == "ds"), ["ds"]);
        s.confirm(Consent::welcome_defaults(), &[], |_| true);
        assert!(!s.consent.as_ref().unwrap().usage("ds"));
        s.confirm(s.consent.clone().unwrap(), &["ds".into()], |_| true);
        let mut again: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        again.prepare_access(false, |_| false);
        assert!(again.pending(|id| id == "ds").is_empty());
        assert!(!again.consent.unwrap().quota("ds"));
    }

    #[test]
    fn welcome_only_approves_tools_present_and_actually_shown() {
        let mut s = Settings::default();
        assert!(s.pending(|_| true).is_empty());
        s.confirm(Consent::welcome_defaults(), &["codex".into(), "ds".into()], |id| id != "ds");
        let c = s.consent.as_ref().unwrap();
        assert!(c.usage("codex") && !c.usage("agy") && !c.usage("ds") && !c.ds_harness_key);
        assert_eq!(s.pending(|id| id == "agy"), ["agy"]);
        s.confirm(Consent::welcome_defaults(), &["agy".into()], |id| id == "agy");
        let c = s.consent.unwrap();
        assert!(c.usage("agy") && c.quota("agy") && !c.usage("claude"));
    }

    #[test]
    fn broken_or_missing_settings_shows_welcome() {
        // 设置文件坏了、空了或被删了，目录里还有账本：按新装处理，弹欢迎页，授权一项都不默认打开
        for content in [
            Some("{\"folded\":tru"), Some(""), None,
            Some(r#"{"schema":4,"folded":false,"consent":{"codex":false,"codex":true}}"#),
            Some(r#"{"schema":4,"folded":false,"consent":{"agyQuota":"true"}}"#),
        ] {
            let d = tempfile::tempdir().unwrap();
            fs::write(d.path().join("codex-ledger.json"), b"{}").unwrap();
            let path = d.path().join("settings.json");
            if let Some(c) = content {
                fs::write(&path, c).unwrap();
            }
            let loaded = load_settings(&path);
            let from_file = loaded.is_some();
            let mut s = loaded.unwrap_or_default();
            assert!(!migrate_settings(&mut s, from_file), "{content:?}");
            assert!(s.consent.is_none() && s.schema == SETTINGS_SCHEMA, "{content:?}");
        }
    }

    #[test]
    fn recognizes_own_launch_agent_only() {
        let own = |exe: &str| format!("<plist><dict><key>Label</key><string>Usage Cockpit</string><key>ProgramArguments</key><array><string>{exe}</string></array></dict></plist>");
        assert!(is_own_launch_agent(&own("/Applications/Usage Cockpit.app/Contents/MacOS/usage-cockpit")));
        assert!(is_own_launch_agent(&own("/Volumes/Usage Cockpit/Usage Cockpit.app/Contents/MacOS/usage-cockpit")));
        // 同名但不是本 App 的启动项不动
        assert!(!is_own_launch_agent(&own("/Applications/Other.app/Contents/MacOS/other")));
        assert!(!is_own_launch_agent(&own("/usr/local/bin/usage-cockpit-helper")));
    }

    #[test]
    fn panel_never_covers_capsule() {
        // 工作区 y = 33、高 923（矮屏），面板 624 高，间隔 8，离屏幕边 8，最矮 240
        let side = |top, bottom| panel_side(top, bottom, 8, 624, (33, 923), 8, 240);
        // 胶囊在上面 / 下面：放得下，照旧
        assert_eq!(side(43, 95), (true, 624));
        assert_eq!(side(850, 900), (false, 624));
        // 胶囊在中间：上下都放不下，放空间大的一边并缩矮，面板不碰胶囊
        let (below, h) = side(300, 350);
        assert!(below && 350 + 8 + h <= 33 + 923 - 8, "下面 {h}");
        let (below, h) = side(600, 650);
        assert!(!below && 600 - 8 - h >= 33 + 8, "上面 {h}");
    }
}
