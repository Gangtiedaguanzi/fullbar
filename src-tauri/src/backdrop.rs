//! 面板"仿 Mica"（Windows）：系统的 Mica 也不是实时模糊，而是把桌面壁纸重度模糊后加一层色调、按屏幕坐标对齐。
//! 这里照做：用 `IDesktopWallpaper` 取面板所在显示器的壁纸文件、填充方式和底色，按显示器缩小、模糊一次，
//! 缓存到 App 数据目录的 `backdrop/`；前端把它当面板圆角元素的背景，按窗口在屏幕上的位置偏移。
//! 这样圆角是 CSS 画的（20px、抗锯齿），失去焦点不变色，拖动不卡。
//!
//! 用户 2026-12-05 同意读取桌面壁纸：只在本机读、本机模糊，壁纸原图和模糊结果都不外传。
//! 读的文件：Windows 报告的当前壁纸文件；轮播 / 聚焦时报告为空的话，读 Windows 自己转码的当前壁纸
//! `%APPDATA%\Microsoft\Windows\Themes\TranscodedWallpaper`。读不到时前端退回纯色半透明。
//!
//! 换壁纸（轮播、聚焦）、换显示器、换缩放比例：每次打开面板、面板移动时重新核对一次（只调几个系统接口、看文件大小和修改时间），
//! 面板开着时每 30 秒再核对一次；变了才重新模糊。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;

/// 面板所在显示器（物理像素）和面板窗口左上角
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub mon_x: i32,
    pub mon_y: i32,
    pub mon_w: u32,
    pub mon_h: u32,
    pub scale: f64,
    pub win_x: i32,
    pub win_y: i32,
}

/// 推给前端：背景图和它相对面板窗口的位置、大小（CSS 像素）
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackdropMsg {
    pub url: Arc<String>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 壁纸的填充方式（和系统"选择契合度"一致）
/// 只有 Windows 的 System::spec_for 会构造完整的模式集合，其他平台只用合成样例测试绘制。
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fit {
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
    Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 一台显示器的壁纸设置
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    /// None = 纯色
    pub path: Option<PathBuf>,
    pub fit: Fit,
    pub bg: [u8; 3],
    /// 这台显示器
    pub mon: Rect,
    /// 全部显示器的外接矩形（跨屏填充用）
    pub union: Rect,
}

/// 缓存图宽度（像素）：模糊很重，低分辨率就够，前端拉伸也看不出
const CANVAS_W: u32 = 320;

pub struct Backdrop {
    /// None = 面板收起了（停止定期核对）
    tx: Mutex<Sender<Option<Place>>>,
    last: Mutex<Option<BackdropMsg>>,
}

impl Backdrop {
    /// 起一个后台线程（低优先级）。`emit` 把结果推给面板。
    pub fn start(cache_dir: PathBuf, emit: impl Fn(&BackdropMsg) + Send + 'static) -> Arc<Self> {
        let (tx, rx) = channel::<Option<Place>>();
        let me = Arc::new(Self { tx: Mutex::new(tx), last: Mutex::new(None) });
        let weak = Arc::downgrade(&me);
        let _ = std::thread::Builder::new().name("backdrop".into()).spawn(move || {
            crate::winfx::lower_current_thread_priority();
            let mut sys = System::new();
            let mut cur: Option<(String, Arc<String>)> = None;
            let mut place: Option<Place> = None;
            loop {
                match rx.recv_timeout(Duration::from_secs(30)) {
                    Ok(mut p) => {
                        // 拖动时会连着来好几个，只做最后一个
                        while let Ok(n) = rx.try_recv() {
                            p = n;
                        }
                        place = p;
                        if place.is_none() {
                            continue;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        // 面板开着时定期核对（轮播、聚焦换了壁纸）；关着时 place 为 None
                        if place.is_none() {
                            continue;
                        }
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                let Some(p) = place else { continue };
                let Some(me) = weak.upgrade() else { return };
                let Some(spec) = sys.spec_for(&p) else {
                    *me.last.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    continue;
                };
                let key = cache_key(&spec);
                let url = match &cur {
                    Some((k, u)) if *k == key => u.clone(),
                    _ => match load_or_make(&cache_dir, &key, &spec) {
                        Some(u) => {
                            let u = Arc::new(u);
                            cur = Some((key, u.clone()));
                            u
                        }
                        None => continue,
                    },
                };
                let msg = message(url, &p);
                let changed = me.last.lock().map(|l| l.as_ref().is_none_or(|o| !Arc::ptr_eq(&o.url, &msg.url) || o.x != msg.x || o.y != msg.y || o.w != msg.w)).unwrap_or(true);
                if let Ok(mut l) = me.last.lock() {
                    *l = Some(msg.clone());
                }
                if changed {
                    emit(&msg);
                }
            }
        });
        me
    }

    /// 面板打开或移动后调用
    pub fn request(&self, p: Place) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(Some(p));
        }
    }

    /// 面板收起：停止定期核对
    pub fn closed(&self) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(None);
        }
    }

    pub fn last(&self) -> Option<BackdropMsg> {
        self.last.lock().ok().and_then(|l| l.clone())
    }
}

/// 背景相对面板窗口：大小 = 显示器（CSS 像素），位置 = 显示器原点相对窗口左上角
pub fn message(url: Arc<String>, p: &Place) -> BackdropMsg {
    let s = if p.scale > 0.0 { p.scale } else { 1.0 };
    BackdropMsg {
        url,
        x: (p.mon_x - p.win_x) as f64 / s,
        y: (p.mon_y - p.win_y) as f64 / s,
        w: p.mon_w as f64 / s,
        h: p.mon_h as f64 / s,
    }
}

fn cache_key(spec: &Spec) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    "v1".hash(&mut h);
    if let Some(p) = &spec.path {
        p.hash(&mut h);
        if let Ok(md) = std::fs::metadata(p) {
            md.len().hash(&mut h);
            crate::common::mtime_ms(&md).hash(&mut h);
        }
    }
    spec.fit.hash(&mut h);
    spec.bg.hash(&mut h);
    (spec.mon.w, spec.mon.h).hash(&mut h);
    if spec.fit == Fit::Span {
        (spec.mon, spec.union).hash(&mut h);
    }
    format!("{:016x}", h.finish())
}

/// 缓存里有就直接用，没有就做一张（JPEG），只留最近 4 张
fn load_or_make(dir: &Path, key: &str, spec: &Spec) -> Option<String> {
    use base64::Engine;
    let file = dir.join(format!("{key}.jpg"));
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(_) => {
            let img = compose(spec)?;
            let mut out = Vec::new();
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
            img.write_with_encoder(enc).ok()?;
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(&file, &out);
            prune(dir, 4);
            out
        }
    };
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn prune(dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut v: Vec<(i64, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jpg"))
        .filter_map(|e| Some((crate::common::mtime_ms(&e.metadata().ok()?), e.path())))
        .collect();
    v.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    for (_, p) in v.into_iter().skip(keep) {
        let _ = std::fs::remove_file(p);
    }
}

/// 按填充方式把壁纸画到"这台显示器"大小的小画布上，再重度模糊
pub fn compose(spec: &Spec) -> Option<image::RgbImage> {
    use image::{imageops, Rgb, RgbImage};
    let (mw, mh) = (spec.mon.w.max(1) as f64, spec.mon.h.max(1) as f64);
    let cw = CANVAS_W;
    let ch = ((cw as f64) * mh / mw).round().max(1.0) as u32;
    let k = cw as f64 / mw; // 画布像素 / 物理像素
    let mut canvas = RgbImage::from_pixel(cw, ch, Rgb(spec.bg));
    if let Some(path) = &spec.path {
        let src = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?.to_rgb8();
        let (iw, ih) = (src.width().max(1) as f64, src.height().max(1) as f64);
        // 目标矩形（画布坐标）：图片缩放后的大小和左上角
        let (tw, th, tx, ty) = match spec.fit {
            Fit::Fill => {
                let s = (cw as f64 / iw).max(ch as f64 / ih);
                (iw * s, ih * s, (cw as f64 - iw * s) / 2.0, (ch as f64 - ih * s) / 2.0)
            }
            Fit::Fit => {
                let s = (cw as f64 / iw).min(ch as f64 / ih);
                (iw * s, ih * s, (cw as f64 - iw * s) / 2.0, (ch as f64 - ih * s) / 2.0)
            }
            Fit::Stretch => (cw as f64, ch as f64, 0.0, 0.0),
            Fit::Center | Fit::Tile => (iw * k, ih * k, (cw as f64 - iw * k) / 2.0, (ch as f64 - ih * k) / 2.0),
            Fit::Span => {
                // 整张图按"填充"铺满全部显示器的外接矩形，这台显示器取其中自己那一块
                let (uw, uh) = (spec.union.w.max(1) as f64 * k, spec.union.h.max(1) as f64 * k);
                let s = (uw / iw).max(uh / ih);
                let ox = (spec.union.x - spec.mon.x) as f64 * k;
                let oy = (spec.union.y - spec.mon.y) as f64 * k;
                (iw * s, ih * s, ox + (uw - iw * s) / 2.0, oy + (uh - ih * s) / 2.0)
            }
        };
        let (rw, rh) = (tw.round().max(1.0) as u32, th.round().max(1.0) as u32);
        // 缩小用 thumbnail（快，适合大幅缩小）；放大（很小的图居中 / 平铺）用三角滤波
        let scaled = if rw <= src.width() && rh <= src.height() {
            imageops::thumbnail(&src, rw, rh)
        } else {
            imageops::resize(&src, rw, rh, imageops::FilterType::Triangle)
        };
        if spec.fit == Fit::Tile {
            // 平铺：从显示器左上角起
            let mut y = 0i64;
            while y < ch as i64 {
                let mut x = 0i64;
                while x < cw as i64 {
                    imageops::overlay(&mut canvas, &scaled, x, y);
                    x += rw as i64;
                }
                y += rh as i64;
            }
        } else {
            imageops::overlay(&mut canvas, &scaled, tx.round() as i64, ty.round() as i64);
        }
    }
    // 模糊半径约为显示器宽度的 4%（Mica 那种只剩色块和明暗的程度）
    Some(imageops::blur(&canvas, cw as f32 * 0.04))
}

// ------------------------------------------------------------------ 系统接口

#[cfg(windows)]
struct System {
    dw: Option<windows::Win32::UI::Shell::IDesktopWallpaper>,
}

#[cfg(windows)]
impl System {
    fn new() -> Self {
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            Self { dw: CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL).ok() }
        }
    }

    fn spec_for(&mut self, p: &Place) -> Option<Spec> {
        use windows::core::{PCWSTR, PWSTR};
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{DSS_ENABLED, DWPOS_CENTER, DWPOS_FILL, DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE};
        if self.dw.is_none() {
            *self = Self::new();
        }
        let dw = self.dw.as_ref()?;
        let take = |s: PWSTR| -> String {
            let v = if s.is_null() { String::new() } else { unsafe { s.to_string().unwrap_or_default() } };
            unsafe { CoTaskMemFree(Some(s.0 as _)) };
            v
        };
        unsafe {
            let n = dw.GetMonitorDevicePathCount().ok()?;
            let (cx, cy) = (p.win_x + 20, p.win_y + 20);
            let mut best: Option<(Rect, String)> = None;
            let mut union: Option<(i32, i32, i32, i32)> = None;
            for i in 0..n {
                let Ok(id) = dw.GetMonitorDevicePathAt(i) else { continue };
                let rect = dw.GetMonitorRECT(PCWSTR(id.0));
                let wall = dw.GetWallpaper(PCWSTR(id.0)).map(take).unwrap_or_default();
                take(id);
                let Ok(r) = rect else { continue };
                if r.right <= r.left || r.bottom <= r.top {
                    continue; // 没接上的显示器
                }
                let u = union.get_or_insert((r.left, r.top, r.right, r.bottom));
                *u = (u.0.min(r.left), u.1.min(r.top), u.2.max(r.right), u.3.max(r.bottom));
                let rect = Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top };
                let exact = r.left == p.mon_x && r.top == p.mon_y;
                let inside = cx >= r.left && cx < r.right && cy >= r.top && cy < r.bottom;
                if exact || (inside && best.is_none()) {
                    best = Some((rect, wall));
                }
            }
            let (mon, wall) = best?;
            let u = union?;
            let fit = match dw.GetPosition().unwrap_or(DWPOS_FILL) {
                x if x == DWPOS_FIT => Fit::Fit,
                x if x == DWPOS_STRETCH => Fit::Stretch,
                x if x == DWPOS_CENTER => Fit::Center,
                x if x == DWPOS_TILE => Fit::Tile,
                x if x == DWPOS_SPAN => Fit::Span,
                _ => Fit::Fill,
            };
            let c = dw.GetBackgroundColor().map(|c| c.0).unwrap_or(0);
            let bg = [(c & 0xff) as u8, ((c >> 8) & 0xff) as u8, ((c >> 16) & 0xff) as u8];
            let slideshow = dw.GetStatus().is_ok_and(|s| (s.0 & DSS_ENABLED.0) != 0);
            let mut path = Some(PathBuf::from(wall)).filter(|p| p.is_file());
            if path.is_none() && slideshow {
                path = transcoded().filter(|p| p.is_file());
            }
            Some(Spec { path, fit, bg, mon, union: Rect { x: u.0, y: u.1, w: u.2 - u.0, h: u.3 - u.1 } })
        }
    }
}

/// 轮播 / 聚焦时系统转码的当前壁纸
#[cfg(windows)]
fn transcoded() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("Microsoft").join("Windows").join("Themes").join("TranscodedWallpaper"))
}

/// 其他系统：Mac 用原生 vibrancy，不走这里
#[cfg(not(windows))]
struct System;

#[cfg(not(windows))]
impl System {
    fn new() -> Self {
        Self
    }
    fn spec_for(&mut self, _p: &Place) -> Option<Spec> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn mon(x: i32, w: i32) -> Rect {
        Rect { x, y: 0, w, h: w * 9 / 16 }
    }

    /// 左红右蓝的虚构壁纸
    fn two_tone(dir: &Path) -> PathBuf {
        let img = RgbImage::from_fn(400, 200, |x, _| if x < 200 { Rgb([220, 30, 30]) } else { Rgb([30, 30, 220]) });
        let p = dir.join("synthetic-wallpaper.png");
        img.save(&p).unwrap();
        p
    }

    #[test]
    fn fill_fit_span_and_solid_color() {
        let dir = tempfile::tempdir().unwrap();
        let path = two_tone(dir.path());
        let m = mon(0, 1600);
        // 填充：左边红、右边蓝
        let s = Spec { path: Some(path.clone()), fit: Fit::Fill, bg: [0, 0, 0], mon: m, union: m };
        let img = compose(&s).unwrap();
        assert_eq!(img.width(), CANVAS_W);
        assert_eq!(img.height(), 180);
        let l = img.get_pixel(10, 90);
        let r = img.get_pixel(CANVAS_W - 10, 90);
        assert!(l[0] > l[2] && r[2] > r[0]);
        // 跨屏：右边那台显示器只拿到图的右半（蓝）
        let right = mon(1600, 1600);
        let union = Rect { x: 0, y: 0, w: 3200, h: 900 };
        let s = Spec { path: Some(path.clone()), fit: Fit::Span, bg: [0, 0, 0], mon: right, union };
        let img = compose(&s).unwrap();
        let px = img.get_pixel(CANVAS_W / 2, 90);
        assert!(px[2] > px[0]);
        // 纯色：整张就是底色
        let s = Spec { path: None, fit: Fit::Fill, bg: [10, 120, 60], mon: m, union: m };
        assert_eq!(*compose(&s).unwrap().get_pixel(50, 50), Rgb([10, 120, 60]));
        // 适应：上下留出底色
        let s = Spec { path: Some(path), fit: Fit::Fit, bg: [0, 200, 0], mon: Rect { x: 0, y: 0, w: 1000, h: 1000 }, union: m };
        let img = compose(&s).unwrap();
        assert!(img.get_pixel(CANVAS_W / 2, 2)[1] > 150);
    }

    #[test]
    fn offsets_are_css_pixels_relative_to_the_window() {
        let p = Place { mon_x: 2560, mon_y: 0, mon_w: 3840, mon_h: 2160, scale: 1.5, win_x: 2560 + 600, win_y: 300 };
        let m = message(Arc::new(String::new()), &p);
        assert_eq!((m.x, m.y, m.w, m.h), (-400.0, -200.0, 2560.0, 1440.0));
    }

    #[test]
    fn cache_is_reused_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let path = two_tone(dir.path());
        let cache = dir.path().join("backdrop");
        let m = mon(0, 1600);
        let s = Spec { path: Some(path), fit: Fit::Fill, bg: [0, 0, 0], mon: m, union: m };
        let key = cache_key(&s);
        let a = load_or_make(&cache, &key, &s).unwrap();
        assert!(a.starts_with("data:image/jpeg;base64,"));
        assert!(cache.join(format!("{key}.jpg")).is_file());
        assert_eq!(load_or_make(&cache, &key, &s).unwrap(), a);
        for i in 0..6 {
            let s2 = Spec { bg: [i, 0, 0], path: None, ..s.clone() };
            load_or_make(&cache, &cache_key(&s2), &s2).unwrap();
        }
        assert!(std::fs::read_dir(&cache).unwrap().count() <= 4);
    }

    /// 本机核对（默认跳过）：只打印填充方式、有没有壁纸文件、扩展名，不打印路径
    #[test]
    #[ignore]
    fn probe_this_machine() {
        let mut sys = System::new();
        let p = Place { mon_x: 0, mon_y: 0, mon_w: 1, mon_h: 1, scale: 1.0, win_x: 10, win_y: 10 };
        match sys.spec_for(&p) {
            Some(s) => println!(
                "fit {:?}, file {}, ext {:?}, bg {:?}, mon {:?}, union {:?}",
                s.fit,
                s.path.is_some(),
                s.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_string()),
                s.bg,
                s.mon,
                s.union
            ),
            None => println!("no wallpaper info"),
        }
    }
}
