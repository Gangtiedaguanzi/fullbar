//! Mac：胶囊或独立面板所在的那块屏上有没有程序全屏（看视频、玩游戏、演示），有就收起面板并隐藏可见的胶囊（`lib.rs::follow_fullscreen`）。
//!
//! 和 Windows 的判断对齐（前台窗口盖满它所在的显示器）：**前台程序**（`NSWorkspace.frontmostApplication`，
//! 不是本程序）在目标窗口那块屏上有窗口盖满整块屏，就算全屏。
//! - 窗口列表用 `CGWindowListCopyWindowInfo`，只取位置大小、层级、透明度、所属进程，不取标题，
//!   不需要屏幕录制权限。本程序自己的窗口（胶囊、面板、菜单栏图标）按进程号排除。
//! - 系统全屏（绿色按钮）的程序在单独的桌面空间里，窗口铺满整块屏。带刘海的屏上全屏窗口从刘海下面开始，
//!   顶上空出一条和菜单栏一样高的边，只看位置分不清它和"铺满"（Dock 自动隐藏时最大化的普通窗口）。
//!   所以普通层级的窗口（在菜单栏下面）盖满了，还要满足任一条才算：前台程序的显示选项
//!   （`currentSystemPresentationOptions`，系统给的是当前活跃程序的选项）里有"全屏 / 隐藏菜单栏"，
//!   或这块屏顶上没有菜单栏，或跨桌面显示的目标窗口不在该前台窗口所在的活跃空间。层级在菜单栏之上、整块盖住的
//!   （游戏、演示的无边框全屏）直接算。
//! - 平时每秒只查一次窗口列表；只有确实有盖满的窗口时，才到主线程问一次前台程序（AppKit 只在主线程调）。
//! - 胶囊"所有桌面可见"，但系统全屏空间里多半不显示它；判断不依赖胶囊在不在屏上，藏了也能照常判断何时退出全屏。

/// 屏幕坐标里的矩形（点；左上角原点，y 向下；和 `CGDisplayBounds`、`kCGWindowBounds` 同一套）：x, y, w, h
pub type Frame = (f64, f64, f64, f64);

/// 窗口列表里的一项（只有这几样，不取标题）
#[derive(Clone, Copy, Debug)]
pub struct Win {
    pub pid: i32,
    pub layer: i32,
    pub alpha: f64,
    pub frame: Frame,
}

/// 怎么盖住一块屏的
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cover {
    /// 整块屏都盖住（不带刘海的屏上全屏、游戏和演示的无边框全屏）
    Full,
    /// 只空出顶上一条（带刘海的屏上全屏；也可能是 Dock 自动隐藏时最大化的普通窗口）
    BelowTop,
}

/// 坐标误差（点）
const EPS: f64 = 1.0;
/// 顶上空出多高以内还算"只空出顶边"（点）。刘海屏默认分辨率下菜单栏约 32–38 点，放大字体时略高
const TOP_SLACK: f64 = 60.0;
/// 菜单栏的窗口层级（kCGMainMenuWindowLevel）
const MENU_BAR_LAYER: i32 = 24;
/// NSApplicationPresentationOptions：自动隐藏菜单栏、隐藏菜单栏、全屏
const AUTO_HIDE_MENU_BAR: usize = 1 << 2;
const HIDE_MENU_BAR: usize = 1 << 3;
const FULL_SCREEN: usize = 1 << 10;

/// 窗口 w 怎么盖住屏 d（盖不住为 None）
pub fn cover(w: Frame, d: Frame) -> Option<Cover> {
    if w.0 > d.0 + EPS || w.0 + w.2 < d.0 + d.2 - EPS || w.1 + w.3 < d.1 + d.3 - EPS {
        return None;
    }
    if w.1 <= d.1 + EPS {
        Some(Cover::Full)
    } else if w.1 <= d.1 + TOP_SLACK {
        Some(Cover::BelowTop)
    } else {
        None
    }
}

/// 点 p 在哪块屏上
pub fn display_of(displays: &[Frame], p: (f64, f64)) -> Option<Frame> {
    displays.iter().copied().find(|d| p.0 >= d.0 && p.0 < d.0 + d.2 && p.1 >= d.1 && p.1 < d.1 + d.3)
}

/// 在屏 d 上盖满的窗口：(所属进程, 层级, 怎么盖的)。不算本程序的、桌面层的（层级 < 0）、全透明的
pub fn candidates(d: Frame, wins: &[Win], own_pid: i32) -> Vec<(i32, i32, Cover)> {
    wins.iter()
        .filter(|w| w.pid != own_pid && w.layer >= 0 && w.alpha > 0.0)
        .filter_map(|w| cover(w.frame, d).map(|c| (w.pid, w.layer, c)))
        .collect()
}

/// 屏 d 顶上现在有没有菜单栏（全屏空间里菜单栏收起，不在屏上）
pub fn menu_bar_on(d: Frame, wins: &[Win]) -> bool {
    wins.iter().any(|w| {
        let f = w.frame;
        w.layer == MENU_BAR_LAYER && w.alpha > 0.0 && (f.1 - d.1).abs() <= EPS && f.3 > 0.0 && f.0 < d.0 + d.2 && f.0 + f.2 > d.0
    })
}

/// 前台程序（进程号 front，显示选项 opts）有候选窗口，并且：它处于全屏 / 隐藏了菜单栏，或屏顶没有菜单栏（menu_bar = false），
/// 或者那个窗口在菜单栏之上、整块盖住。仅刘海顶边候选可额外参考目标窗口的 Space 状态。
pub fn decide(cands: &[(i32, i32, Cover)], front: i32, opts: usize, menu_bar: bool, own_pid: i32, on_space: Option<bool>) -> bool {
    if front <= 0 || front == own_pid {
        return false;
    }
    let bar_gone = opts & (FULL_SCREEN | AUTO_HIDE_MENU_BAR | HIDE_MENU_BAR) != 0 || !menu_bar;
    cands.iter().any(|&(pid, layer, c)| {
        pid == front && (bar_gone
            || (c == Cover::Full && layer > MENU_BAR_LAYER)
            || (c == Cover::BelowTop && layer == 0 && on_space == Some(false)))
    })
}

/// 目标窗口所在的屏上有没有程序全屏。主线程一时没空回话（问不到前台程序）时为 None，调用方维持原状
#[cfg(target_os = "macos")]
pub fn window_on_fullscreen(anchor: &tauri::WebviewWindow) -> Option<bool> {
    // outer_position / outer_size 是屏幕坐标（点）乘以窗口的缩放比例，除回去就是点
    let (Ok(p), Ok(s), Ok(scale)) = (anchor.outer_position(), anchor.outer_size(), anchor.scale_factor()) else { return Some(false) };
    if scale <= 0.0 {
        return Some(false);
    }
    let center = ((p.x as f64 + s.width as f64 / 2.0) / scale, (p.y as f64 + s.height as f64 / 2.0) / scale);
    let Some(d) = display_of(&mac::displays(), center) else { return Some(false) };
    let wins = mac::windows();
    let own = std::process::id() as i32;
    let cands = candidates(d, &wins, own);
    if cands.is_empty() {
        return Some(false);
    }
    let (front, opts, on_space) = front_app(anchor)?;
    let menu = menu_bar_on(d, &wins);
    let full = decide(&cands, front, opts, menu, own, on_space);
    #[cfg(debug_assertions)]
    {
        use tauri::Manager;
        if super::native_demo(anchor.app_handle()) {
            let cover = cands.iter().find(|c| c.0 == front).map(|c| (c.1, c.2));
            super::qa_panel_log(anchor.app_handle(), format_args!(
                "fullscreen-check target={} cover={cover:?} menu={menu} options={opts} on-space={on_space:?} full={full}", anchor.label()));
        }
    }
    Some(full)
}

/// 前台程序的进程号和当前的显示选项（到主线程取，最多等 500ms）
#[cfg(target_os = "macos")]
fn front_app(anchor: &tauri::WebviewWindow) -> Option<(i32, usize, Option<bool>)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let window = anchor.clone();
    anchor.run_on_main_thread(move || {
        let app = unsafe { mac::front_app() };
        let on_space = window.ns_window().ok().and_then(|ptr| {
            use objc2::runtime::{AnyObject, Bool};
            let win = ptr as *mut AnyObject;
            if win.is_null() { return None; }
            let active: Bool = unsafe { objc2::msg_send![win, isOnActiveSpace] };
            Some(active.as_bool())
        });
        let _ = tx.send(app.map(|(pid, opts)| (pid, opts, on_space)));
    })
    .ok()?;
    rx.recv_timeout(std::time::Duration::from_millis(500)).ok().flatten()
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{Frame, Win};
    use std::ffi::c_void;

    type CFTypeRef = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    /// kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements
    const ON_SCREEN_NO_DESKTOP: u32 = (1 << 0) | (1 << 4);
    /// CFNumberType：kCFNumberSInt32Type、kCFNumberFloat64Type
    const SINT32: isize = 3;
    const FLOAT64: isize = 6;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
        fn CGRectMakeWithDictionaryRepresentation(dict: CFTypeRef, rect: *mut CGRect) -> bool;
        static kCGWindowLayer: CFTypeRef;
        static kCGWindowOwnerPID: CFTypeRef;
        static kCGWindowAlpha: CFTypeRef;
        static kCGWindowBounds: CFTypeRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, i: isize) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFNumberGetValue(number: CFTypeRef, kind: isize, out: *mut c_void) -> bool;
        fn CFRelease(cf: CFTypeRef);
    }

    /// 各块屏的范围（点）
    pub fn displays() -> Vec<Frame> {
        let mut ids = [0u32; 16];
        let mut n = 0u32;
        if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) } != 0 {
            return Vec::new();
        }
        ids[..(n as usize).min(ids.len())]
            .iter()
            .map(|&id| {
                let r = unsafe { CGDisplayBounds(id) };
                (r.x, r.y, r.w, r.h)
            })
            .collect()
    }

    unsafe fn number<T: Default>(dict: CFTypeRef, key: CFTypeRef, kind: isize) -> Option<T> {
        let v = CFDictionaryGetValue(dict, key);
        let mut out = T::default();
        (!v.is_null() && CFNumberGetValue(v, kind, &mut out as *mut T as *mut c_void)).then_some(out)
    }

    /// 屏上的窗口，从前到后（不含桌面）。只取层级、所属进程、透明度、位置大小，不取标题
    pub fn windows() -> Vec<Win> {
        unsafe {
            let list = CGWindowListCopyWindowInfo(ON_SCREEN_NO_DESKTOP, 0);
            if list.is_null() {
                return Vec::new();
            }
            let n = CFArrayGetCount(list);
            let mut out = Vec::with_capacity(n.max(0) as usize);
            for i in 0..n {
                let d = CFArrayGetValueAtIndex(list, i);
                if d.is_null() {
                    continue;
                }
                let (Some(layer), Some(pid)) = (number::<i32>(d, kCGWindowLayer, SINT32), number::<i32>(d, kCGWindowOwnerPID, SINT32)) else { continue };
                let alpha = number::<f64>(d, kCGWindowAlpha, FLOAT64).unwrap_or(1.0);
                let b = CFDictionaryGetValue(d, kCGWindowBounds);
                let mut r = CGRect::default();
                if b.is_null() || !CGRectMakeWithDictionaryRepresentation(b, &mut r) {
                    continue;
                }
                out.push(Win { pid, layer, alpha, frame: (r.x, r.y, r.w, r.h) });
            }
            CFRelease(list);
            out
        }
    }

    /// 前台程序的进程号和系统当前的显示选项（活跃程序设的）。只能在主线程调用
    pub unsafe fn front_app() -> Option<(i32, usize)> {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        objc2::rc::autoreleasepool(|_| {
            let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            if ws.is_null() {
                return None;
            }
            let app: *mut AnyObject = msg_send![ws, frontmostApplication];
            if app.is_null() {
                return None;
            }
            let pid: i32 = msg_send![app, processIdentifier];
            let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let opts: usize = if ns_app.is_null() { 0 } else { msg_send![ns_app, currentSystemPresentationOptions] };
            Some((pid, opts))
        })
    }

    #[cfg(test)]
    mod tests {
        /// 本机实测用（cargo test probe -- --ignored --nocapture）：打印各屏范围、菜单栏层的窗口、盖满胶囊所在屏的候选。
        /// 只打印位置大小、层级、进程号，不读标题
        #[test]
        #[ignore]
        fn probe() {
            let ds = super::displays();
            println!("displays: {ds:?}");
            let ws = super::windows();
            println!("windows on screen: {}", ws.len());
            for d in &ds {
                println!("display {d:?}: menu bar on = {}", super::super::menu_bar_on(*d, &ws));
                for w in ws.iter().filter(|w| w.layer == 24 || w.layer == 25).take(6) {
                    println!("  layer {} pid {} frame {:?}", w.layer, w.pid, w.frame);
                }
                println!("  candidates: {:?}", super::super::candidates(*d, &ws, std::process::id() as i32));
            }
            println!("front app: {:?}", unsafe { super::front_app() });
        }

        /// 窗口列表和屏幕范围的系统调用能正常解析（CI 的无人值守机器上可能是空的，只要不崩）
        #[test]
        fn system_calls_parse() {
            let ds = super::displays();
            assert!(ds.iter().all(|d| d.2 >= 0.0 && d.3 >= 0.0));
            let ws = super::windows();
            assert!(ws.iter().all(|w| w.frame.2 >= 0.0 && w.frame.3 >= 0.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一块 1512×982 的刘海屏（菜单栏 / 刘海 37 点）和它右边一块 2560×1440 的外接屏
    const BUILTIN: Frame = (0.0, 0.0, 1512.0, 982.0);
    const EXTERNAL: Frame = (1512.0, -200.0, 2560.0, 1440.0);
    const OWN: i32 = 100;
    const VIDEO: i32 = 200;
    const EDITOR: i32 = 300;
    const OVERLAY: i32 = 400;

    fn win(pid: i32, layer: i32, frame: Frame) -> Win {
        Win { pid, layer, alpha: 1.0, frame }
    }
    fn menu_bar(d: Frame) -> Win {
        win(1, MENU_BAR_LAYER, (d.0, d.1, d.2, 37.0))
    }

    #[test]
    fn cover_kinds() {
        assert_eq!(cover(BUILTIN, BUILTIN), Some(Cover::Full));
        // 窗口比屏大一点（有的程序全屏时四周多出几点）
        assert_eq!(cover((-4.0, -4.0, 1520.0, 990.0), BUILTIN), Some(Cover::Full));
        // 刘海屏全屏：从刘海下面开始
        assert_eq!(cover((0.0, 37.0, 1512.0, 945.0), BUILTIN), Some(Cover::BelowTop));
        // 普通最大化（Dock 在下面占了位置）、差一点宽、半屏：都不算
        assert_eq!(cover((0.0, 37.0, 1512.0, 880.0), BUILTIN), None);
        assert_eq!(cover((0.0, 0.0, 1500.0, 982.0), BUILTIN), None);
        assert_eq!(cover((0.0, 0.0, 756.0, 982.0), BUILTIN), None);
        // 顶上空太多
        assert_eq!(cover((0.0, 120.0, 1512.0, 862.0), BUILTIN), None);
        // 外接屏（y 是负的）
        assert_eq!(cover(EXTERNAL, EXTERNAL), Some(Cover::Full));
        assert_eq!(cover(EXTERNAL, BUILTIN), None);
    }

    #[test]
    fn picks_display_under_capsule() {
        let ds = [BUILTIN, EXTERNAL];
        assert_eq!(display_of(&ds, (1400.0, 60.0)), Some(BUILTIN));
        assert_eq!(display_of(&ds, (3000.0, -100.0)), Some(EXTERNAL));
        assert_eq!(display_of(&ds, (-10.0, 10.0)), None);
    }

    #[test]
    fn ignores_own_desktop_and_transparent_windows() {
        let wins = [
            win(OWN, 3, BUILTIN),
            win(OWN, 0, BUILTIN),
            win(VIDEO, -20, BUILTIN),
            Win { pid: OVERLAY, layer: 30, alpha: 0.0, frame: BUILTIN },
        ];
        assert!(candidates(BUILTIN, &wins, OWN).is_empty());
    }

    #[test]
    fn full_cover_by_front_app_hides() {
        // 不带刘海的屏上系统全屏：整块盖住，菜单栏收起
        let wins = [win(VIDEO, 0, BUILTIN)];
        let c = candidates(BUILTIN, &wins, OWN);
        assert!(decide(&c, VIDEO, 0, menu_bar_on(BUILTIN, &wins), OWN, None));
        assert!(decide(&c, VIDEO, FULL_SCREEN, true, OWN, None));
        // 盖满的程序不在前台（比如屏幕变暗、调色类工具的全屏透明层）：不算
        assert!(!decide(&c, EDITOR, FULL_SCREEN, false, OWN, None));
        // 前台是本程序（点了胶囊、面板）：不算
        assert!(!decide(&c, OWN, FULL_SCREEN, false, OWN, None));
        assert!(!decide(&c, 0, FULL_SCREEN, false, OWN, None));
    }

    #[test]
    fn borderless_above_menu_bar_hides() {
        // 游戏、演示：层级在菜单栏之上，整块盖住，菜单栏还"在"（被盖在下面），也没有设显示选项
        let wins = [menu_bar(BUILTIN), win(VIDEO, 1000, BUILTIN)];
        let c = candidates(BUILTIN, &wins, OWN);
        assert!(decide(&c, VIDEO, 0, menu_bar_on(BUILTIN, &wins), OWN, None));
        // 普通层级、比屏还大但菜单栏压在上面：不算全屏
        let wins = [menu_bar(BUILTIN), win(EDITOR, 0, (-10.0, -10.0, 1600.0, 1000.0))];
        let c = candidates(BUILTIN, &wins, OWN);
        assert!(!decide(&c, EDITOR, 0, menu_bar_on(BUILTIN, &wins), OWN, None));
        // 隐藏了菜单栏的普通层级无边框全屏
        assert!(decide(&c, EDITOR, HIDE_MENU_BAR, true, OWN, None));
    }

    #[test]
    fn notch_fullscreen_needs_fullscreen_signal() {
        let fs = (0.0, 37.0, 1512.0, 945.0);
        // 系统全屏空间：菜单栏收起
        let in_space = [win(VIDEO, 0, fs)];
        let c = candidates(BUILTIN, &in_space, OWN);
        assert!(decide(&c, VIDEO, 0, menu_bar_on(BUILTIN, &in_space), OWN, None));
        // 鼠标移到顶上把菜单栏叫出来时，前台程序的显示选项里还有"全屏"：仍然算
        let revealed = [menu_bar(BUILTIN), win(VIDEO, 0, fs)];
        let c = candidates(BUILTIN, &revealed, OWN);
        assert!(decide(&c, VIDEO, FULL_SCREEN | AUTO_HIDE_MENU_BAR, menu_bar_on(BUILTIN, &revealed), OWN, None));
        // Dock 自动隐藏时最大化的普通窗口：位置一样，但菜单栏在、没有全屏选项，不算
        let filled = [menu_bar(BUILTIN), win(EDITOR, 0, fs)];
        let c = candidates(BUILTIN, &filled, OWN);
        assert!(!decide(&c, EDITOR, 0, menu_bar_on(BUILTIN, &filled), OWN, None));
    }

    #[test]
    fn notch_space_excludes_capsule_even_with_menu_visible() {
        let screen = (0., 0., 1470., 956.);
        let native = win(VIDEO, 0, (0., 33., 1470., 923.));
        let c = candidates(screen, &[native], OWN);
        assert_eq!(c, [(VIDEO, 0, Cover::BelowTop)]);
        // 只知道几何形状不够。普通最大化、查不到 Space、其他前台程序都不能触发。
        assert!(!decide(&c, VIDEO, 0, true, OWN, Some(true)));
        assert!(!decide(&c, VIDEO, 0, true, OWN, None));
        assert!(!decide(&c, EDITOR, 0, true, OWN, Some(false)));
        assert!(!decide(&[], VIDEO, 0, true, OWN, Some(false)));
        assert!(decide(&c, VIDEO, 0, true, OWN, Some(false)));
    }

    #[test]
    fn only_the_capsule_display_counts() {
        // 外接屏上全屏看视频，胶囊在内建屏
        let wins = [menu_bar(BUILTIN), win(VIDEO, 0, EXTERNAL)];
        assert!(candidates(BUILTIN, &wins, OWN).is_empty());
        let c = candidates(EXTERNAL, &wins, OWN);
        assert!(decide(&c, VIDEO, FULL_SCREEN, menu_bar_on(EXTERNAL, &wins), OWN, None));
    }

    #[test]
    fn menu_bar_detection() {
        assert!(menu_bar_on(BUILTIN, &[menu_bar(BUILTIN)]));
        // 外接屏的菜单栏不算内建屏的
        assert!(!menu_bar_on(BUILTIN, &[menu_bar(EXTERNAL)]));
        // 收起时移到屏幕上方，或全透明
        assert!(!menu_bar_on(BUILTIN, &[win(1, MENU_BAR_LAYER, (0.0, -37.0, 1512.0, 37.0))]));
        assert!(!menu_bar_on(BUILTIN, &[Win { alpha: 0.0, ..menu_bar(BUILTIN) }]));
        // 菜单栏图标（层级 25）不算菜单栏本身
        assert!(!menu_bar_on(BUILTIN, &[win(1, 25, (1400.0, 0.0, 30.0, 37.0))]));
    }
}
