//! 平台相关的小工具：后台线程降优先级、面板窗口材质。

/// 把当前线程放进后台模式（CPU 和磁盘 I/O 都降为低优先级）。
/// Windows：THREAD_MODE_BACKGROUND_BEGIN；Mac：PRIO_DARWIN_BG（和 Spotlight 索引同一档）。
pub fn lower_current_thread_priority() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    #[cfg(target_os = "macos")]
    unsafe {
        libc::setpriority(libc::PRIO_DARWIN_THREAD, 0, libc::PRIO_DARWIN_BG);
    }
}

/// 把窗口裁成圆角矩形（逻辑像素半径）。Windows 11 给无边框窗口的系统圆角只有 8px，
/// 和面板里的模块圆角不同心；用系统材质时靠这一步得到大圆角。
pub fn round_window(window: &tauri::WebviewWindow, radius: f64) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
        let (Ok(hwnd), Ok(size), Ok(scale)) = (window.hwnd(), window.outer_size(), window.scale_factor()) else { return };
        let d = (radius * 2.0 * scale).round() as i32;
        unsafe {
            let rgn = CreateRoundRectRgn(0, 0, size.width as i32 + 1, size.height as i32 + 1, d, d);
            // 成功后区域归系统管，不用自己释放
            SetWindowRgn(hwnd.0 as _, rgn, 1);
        }
    }
    let _ = (window, radius);
}

/// 一次同时改窗口位置和大小（单位见 lib.rs 的 UNIT_IS_POINT：Windows 物理像素，Mac 点）。Windows 用一次 SetWindowPos，
/// 免得先改大小、再挪位置之间闪出一帧错位（胶囊 ↔ 圆点往左长 / 往右收时）；其他平台分两步。
pub fn set_bounds(window: &tauri::WebviewWindow, x: i32, y: i32, w: i32, h: i32) -> tauri::Result<()> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
        let hwnd = window.hwnd()?;
        unsafe { SetWindowPos(hwnd.0 as _, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        window.set_size(tauri::LogicalSize::new(w as f64, h as f64))?;
        window.set_position(tauri::LogicalPosition::new(x as f64, y as f64))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        window.set_size(tauri::PhysicalSize::new(w as u32, h as u32))?;
        window.set_position(tauri::PhysicalPosition::new(x, y))
    }
}

/// Mac：面板展开（open）/ 收回的外形交给系统动画（Core Animation，见 mac::animate_shape）。
/// 原生模糊层是窗口里的一整块，前端的 clip-path 裁不到它，跟着前端长开总会对不上；改成给整个窗口内容
/// （模糊层 + 网页）挂同一个遮罩，从胶囊（224×56，中心在 anchor；above = 面板在胶囊上方，从底边长出）长成整块面板，
/// 第一帧起就是毛玻璃。不在主线程时转到主线程做。其他平台什么都不做。
pub fn animate_panel_shape(window: &tauri::WebviewWindow, open: bool, above: bool, anchor: f64) {
    #[cfg(target_os = "macos")]
    {
        if unsafe { libc::pthread_main_np() } == 0 {
            let w = window.clone();
            let _ = window.run_on_main_thread(move || animate_panel_shape(&w, open, above, anchor));
            return;
        }
        if let Ok(ns_window) = window.ns_window() {
            unsafe { mac::animate_shape(ns_window.cast(), open, above, anchor) };
        }
    }
    let _ = (window, open, above, anchor);
}

/// Mac：展开播完后摘掉遮罩（之后窗口可能因为换屏改大小，遮罩不会跟着变；圆角本来就由模糊层和 CSS 各自画）。
/// 只能在主线程调用。其他平台什么都不做。
pub fn clear_panel_shape(window: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    if let Ok(ns_window) = window.ns_window() {
        unsafe { mac::clear_shape(ns_window.cast()) };
    }
    let _ = window;
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::encode::{Encode, Encoding, RefEncode};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, msg_send};
    use std::ffi::CStr;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        w: f64,
        h: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        origin: Point,
        size: Size,
    }
    unsafe impl Encode for Point {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[Encoding::Double, Encoding::Double]);
    }
    unsafe impl Encode for Size {
        const ENCODING: Encoding = Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]);
    }
    unsafe impl Encode for Rect {
        const ENCODING: Encoding = Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
    }
    /// CGColorRef 指向的结构（不透明）
    #[repr(C)]
    struct CGColor {
        _p: [u8; 0],
    }
    unsafe impl RefEncode for CGColor {
        const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGColor", &[]));
    }

    /// 胶囊的大小（和前端 styles.css 的收起外形一致）
    const CAP: Size = Size { w: 224.0, h: 56.0 };
    /// 和前端 --ease-spring 同一个弹簧（response 0.5s、阻尼比 0.86）：刚度 (2π/0.5)²，阻尼 4π·0.86/0.5，质量 1
    const STIFFNESS: f64 = 157.91;
    const DAMPING: f64 = 21.61;

    /// 遮罩层的一个样子：大小、中心、圆角、透明度
    #[derive(Clone, Copy)]
    struct Shape {
        size: Size,
        center: Point,
        radius: f64,
        alpha: f32,
    }

    unsafe fn ns_string(s: &CStr) -> Retained<AnyObject> {
        msg_send![class!(NSString), stringWithUTF8String: s.as_ptr()]
    }
    unsafe fn rect_value(size: Size) -> Retained<AnyObject> {
        msg_send![class!(NSValue), valueWithRect: Rect { origin: Point { x: 0.0, y: 0.0 }, size }]
    }
    unsafe fn point_value(p: Point) -> Retained<AnyObject> {
        msg_send![class!(NSValue), valueWithPoint: p]
    }
    unsafe fn number(v: f64) -> Retained<AnyObject> {
        msg_send![class!(NSNumber), numberWithDouble: v]
    }

    /// 遮罩现在屏幕上的样子（动画进行到一半时取 presentationLayer），没有遮罩时为 None
    unsafe fn current(mask: *mut AnyObject) -> Option<Shape> {
        if mask.is_null() {
            return None;
        }
        let p: *mut AnyObject = msg_send![mask, presentationLayer];
        let l = if p.is_null() { mask } else { p };
        let b: Rect = msg_send![l, bounds];
        Some(Shape { size: b.size, center: msg_send![l, position], radius: msg_send![l, cornerRadius], alpha: msg_send![l, opacity] })
    }

    unsafe fn set(mask: *mut AnyObject, s: &Shape) {
        let _: () = msg_send![mask, setBounds: Rect { origin: Point { x: 0.0, y: 0.0 }, size: s.size }];
        let _: () = msg_send![mask, setPosition: s.center];
        let _: () = msg_send![mask, setCornerRadius: s.radius];
        let _: () = msg_send![mask, setOpacity: s.alpha];
    }

    /// 给遮罩加一段动画：spring = 弹簧（时长取弹簧走完的时间），否则按 timing（系统曲线名）走 secs 秒
    unsafe fn animate(mask: *mut AnyObject, key: &CStr, from: &AnyObject, to: &AnyObject, spring: bool, secs: f64, timing: &CStr) {
        let key = ns_string(key);
        let a: Retained<AnyObject> = if spring {
            let a: Retained<AnyObject> = msg_send![class!(CASpringAnimation), animationWithKeyPath: &*key];
            let _: () = msg_send![&*a, setMass: 1.0f64];
            let _: () = msg_send![&*a, setStiffness: STIFFNESS];
            let _: () = msg_send![&*a, setDamping: DAMPING];
            a
        } else {
            let a: Retained<AnyObject> = msg_send![class!(CABasicAnimation), animationWithKeyPath: &*key];
            let f: Retained<AnyObject> = msg_send![class!(CAMediaTimingFunction), functionWithName: &*ns_string(timing)];
            let _: () = msg_send![&*a, setTimingFunction: &*f];
            a
        };
        let _: () = msg_send![&*a, setDuration: secs];
        let _: () = msg_send![&*a, setFromValue: from];
        let _: () = msg_send![&*a, setToValue: to];
        let _: () = msg_send![mask, addAnimation: &*a, forKey: &*key];
    }

    /// 给窗口的内容视图挂遮罩并播动画。展开：外形走弹簧 0.64s（和前端原来的 clip-path 一样），透明度 0.16s 淡入；
    /// 收回：外形和透明度 0.22s 先慢后快缩回胶囊（后台 0.24s 后藏窗口）。动画半途反向时从屏幕上现在的样子接着走。
    pub unsafe fn animate_shape(ns_window: *mut AnyObject, open: bool, above: bool, anchor: f64) {
        let view: *mut AnyObject = msg_send![ns_window, contentView];
        if view.is_null() {
            return;
        }
        let _: () = msg_send![view, setWantsLayer: Bool::YES];
        let layer: *mut AnyObject = msg_send![view, layer];
        if layer.is_null() {
            return;
        }
        let bounds: Rect = msg_send![view, bounds];
        let (w, h) = (bounds.size.w, bounds.size.h);
        // 胶囊那头：面板在胶囊下方时是顶边。没翻转的视图 y 轴朝上，顶边在 h
        let flipped: Bool = msg_send![view, isFlipped];
        let cy = if !above != flipped.as_bool() { h - CAP.h / 2.0 } else { CAP.h / 2.0 };
        let capsule = Shape { size: CAP, center: Point { x: anchor, y: cy }, radius: CAP.h / 2.0, alpha: 0.0 };
        let full = Shape { size: Size { w, h }, center: Point { x: w / 2.0, y: h / 2.0 }, radius: crate::PANEL_RADIUS, alpha: 1.0 };

        let mut mask: *mut AnyObject = msg_send![layer, mask];
        let now = current(mask);
        if mask.is_null() {
            let m: Retained<AnyObject> = msg_send![class!(CALayer), layer];
            let black: *mut AnyObject = msg_send![class!(NSColor), blackColor];
            let black: *const CGColor = msg_send![black, CGColor];
            let _: () = msg_send![&*m, setBackgroundColor: black];
            let _: () = msg_send![layer, setMask: &*m];
            // 遮罩由 layer 持有
            mask = Retained::as_ptr(&m) as *mut AnyObject;
        }
        let (from, to) = if open {
            // 通常从胶囊长出；收回还没播完（窗口还没藏）又被打开，就从现在的样子接着长
            (now.filter(|s| s.alpha > 0.01).unwrap_or(capsule), full)
        } else {
            (now.unwrap_or(full), capsule)
        };

        let _: () = msg_send![class!(CATransaction), begin];
        let _: () = msg_send![class!(CATransaction), setDisableActions: Bool::YES];
        set(mask, &to);
        let (spring, secs, timing) = if open { (true, 0.64, c"easeOut") } else { (false, 0.22, c"easeIn") };
        // 系统开着"减少动态效果"：不从胶囊长出 / 缩回，只淡入淡出（和前端 prefers-reduced-motion 的处理一致）
        let ws: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let reduce: Bool = if ws.is_null() { Bool::NO } else { msg_send![ws, accessibilityDisplayShouldReduceMotion] };
        if !reduce.as_bool() {
            animate(mask, c"bounds", &rect_value(from.size), &rect_value(to.size), spring, secs, timing);
            animate(mask, c"position", &point_value(from.center), &point_value(to.center), spring, secs, timing);
            animate(mask, c"cornerRadius", &number(from.radius), &number(to.radius), spring, secs, timing);
        }
        let fade = if open { 0.16 } else { 0.22 };
        animate(mask, c"opacity", &number(from.alpha as f64), &number(to.alpha as f64), false, fade, timing);
        let _: () = msg_send![class!(CATransaction), commit];
    }

    pub unsafe fn clear_shape(ns_window: *mut AnyObject) {
        let view: *mut AnyObject = msg_send![ns_window, contentView];
        if view.is_null() {
            return;
        }
        let layer: *mut AnyObject = msg_send![view, layer];
        if !layer.is_null() {
            let _: () = msg_send![layer, setMask: std::ptr::null_mut::<AnyObject>()];
        }
    }
}

/// Mac：面板打开期间挂成胶囊的子窗口（attach = false 时摘下）。拖胶囊时由系统让两个窗口一起移动，跟手、不掉帧；
/// 否则每个移动事件都要重摆一次面板（挪位置 + 重设大小，网页跟着重排），又慢又落后一步。不在主线程时转到主线程做。其他平台什么都不做。
pub fn attach_child(parent: &tauri::WebviewWindow, child: &tauri::WebviewWindow, attach: bool) {
    #[cfg(target_os = "macos")]
    {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        /// NSWindowOrderingMode::NSWindowAbove
        const ABOVE: isize = 1;
        if unsafe { libc::pthread_main_np() } == 0 {
            let (p, c) = (parent.clone(), child.clone());
            let _ = parent.run_on_main_thread(move || attach_child(&p, &c, attach));
            return;
        }
        let (Ok(p), Ok(c)) = (parent.ns_window(), child.ns_window()) else { return };
        let (p, c) = (p as *mut AnyObject, c as *mut AnyObject);
        unsafe {
            let current: *mut AnyObject = msg_send![c, parentWindow];
            if attach && current != p {
                let _: () = msg_send![p, addChildWindow: c, ordered: ABOVE];
            } else if !attach && current == p {
                let _: () = msg_send![p, removeChildWindow: c];
            }
        }
    }
    let _ = (parent, child, attach);
}

/// Mac：窗口的系统外观跟着设置里的"外观"走（system = 不指定，跟随系统，系统换深浅时自动跟着换）。
/// 面板的原生模糊材质随窗口外观换深浅，网页里的 prefers-color-scheme 也按它算；
/// 以前固定成深色，浅色主题下面板底还是深色毛玻璃，"跟随系统"时面板也一直判断成深色。
#[cfg(target_os = "macos")]
pub fn apply_appearance(window: &tauri::WebviewWindow, appearance: &str) {
    let theme = match appearance {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    };
    let _ = window.set_theme(theme);
}

/// 给面板窗口加系统材质：Windows 先试 Acrylic（实时模糊窗口后面的内容），再试 Mica（取壁纸色调）；
/// Mac 用原生 NSVisualEffectView（HUD 材质，圆角和前端一致；深浅跟着窗口外观走，见 apply_appearance）。
/// 都拿不到就返回 "none"，前端改用纯色半透明。
pub fn apply_panel_material(window: &tauri::WebviewWindow) -> &'static str {
    #[cfg(target_os = "macos")]
    {
        use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};
        if apply_vibrancy(window, NSVisualEffectMaterial::HudWindow, Some(NSVisualEffectState::Active), Some(crate::PANEL_RADIUS)).is_ok() {
            return "vibrancy";
        }
    }
    #[cfg(windows)]
    {
        // 深色材质：先把窗口切到深色模式，系统 Acrylic / Mica 才会用深色底
        let _ = window.set_theme(Some(tauri::Theme::Dark));
        if window_vibrancy::apply_acrylic(window, Some((24, 24, 28, 160))).is_ok() {
            return "acrylic";
        }
        if window_vibrancy::apply_mica(window, Some(true)).is_ok() {
            return "mica";
        }
    }
    let _ = window;
    "none"
}
