//! 胶囊位置：按显示器记住、贴边、换屏 / 换缩放比例后恢复。纯计算，窗口操作在 lib.rs。
//!
//! - 位置按"在这台显示器工作区里的相对位置"记（0 = 贴左 / 上，1 = 贴右 / 下），每台显示器各记一份，
//!   键是显示器名。拔掉显示器时回到主屏的同一相对位置；插回来回到原来那台。
//! - 换缩放比例、换分辨率：相对位置不变，按新的工作区重算，保证整个胶囊在屏幕里。
//! - 拖完松手离工作区边缘 24px 以内，就贴到离边 10px 的地方（逻辑像素，按这台显示器的缩放算）。

/// (x, y, w, h)，物理像素
pub type Rect = (i32, i32, i32, i32);

/// 离边多近算"想贴边"、贴上后离边多远（逻辑像素）
const SNAP_WITHIN: f64 = 24.0;
const SNAP_GAP: f64 = 10.0;

/// 窗口在工作区里的相对位置（0..=1）
pub fn rel_of(win: Rect, area: Rect) -> (f64, f64) {
    let free = |a: i32, w: i32| (a - w).max(1) as f64;
    let rx = ((win.0 - area.0) as f64 / free(area.2, win.2)).clamp(0.0, 1.0);
    let ry = ((win.1 - area.1) as f64 / free(area.3, win.3)).clamp(0.0, 1.0);
    (rx, ry)
}

/// 相对位置 → 窗口左上角（整个窗口落在工作区里）
pub fn pos_from_rel(rel: (f64, f64), size: (i32, i32), area: Rect) -> (i32, i32) {
    let x = area.0 + ((area.2 - size.0).max(0) as f64 * rel.0.clamp(0.0, 1.0)).round() as i32;
    let y = area.1 + ((area.3 - size.1).max(0) as f64 * rel.1.clamp(0.0, 1.0)).round() as i32;
    (x, y)
}

/// 松手后贴边：返回新位置（不用动时 None）。`inset` 是窗口四周留给阴影的透明边（物理像素），按看得见的胶囊算距离。
pub fn snap(win: Rect, area: Rect, scale: f64, inset: i32) -> Option<(i32, i32)> {
    let within = (SNAP_WITHIN * scale).round() as i32;
    let gap = (SNAP_GAP * scale).round() as i32 - inset;
    let (mut x, mut y) = (win.0, win.1);
    let left = win.0 + inset - area.0;
    let right = area.0 + area.2 - (win.0 + win.2 - inset);
    let top = win.1 + inset - area.1;
    let bottom = area.1 + area.3 - (win.1 + win.3 - inset);
    if left.abs() < within && left <= right {
        x = area.0 + gap;
    } else if right.abs() < within {
        x = area.0 + area.2 - win.2 - gap;
    }
    if top.abs() < within && top <= bottom {
        y = area.1 + gap;
    } else if bottom.abs() < within {
        y = area.1 + area.3 - win.3 - gap;
    }
    // 不管贴没贴边，都不能跑出工作区
    x = x.clamp(area.0, (area.0 + area.2 - win.2).max(area.0));
    y = y.clamp(area.1, (area.1 + area.3 - win.3).max(area.1));
    ((x, y) != (win.0, win.1)).then_some((x, y))
}

/// 窗口中心落在哪个工作区（都不在就取离得最近的）
pub fn pick_area(win: Rect, areas: &[Rect]) -> Option<usize> {
    let (cx, cy) = (win.0 + win.2 / 2, win.1 + win.3 / 2);
    let dist = |a: &Rect| {
        let dx = (a.0 - cx).max(cx - (a.0 + a.2)).max(0) as i64;
        let dy = (a.1 - cy).max(cy - (a.1 + a.3)).max(0) as i64;
        dx * dx + dy * dy
    };
    areas.iter().enumerate().min_by_key(|(_, a)| dist(a)).map(|(i, _)| i)
}

/// 胶囊 ↔ 圆点换宽度后的横坐标，和"是不是右边不动"（前端按它决定往哪边收、往哪边长）。
/// 圆点就是胶囊左端的圆环：平常左边不动（折叠时圆环原地、其余部分收进去；展开时从圆点向右长）。
/// 贴在工作区右边（离边 24px 以内）时右边不动；展开时右边放不下也改成右边不动。不管哪种都不出工作区。
/// inset：窗口四周给阴影留的透明边（物理像素）。
pub fn fold_x(win: Rect, new_w: i32, area: Rect, scale: f64, inset: i32) -> (i32, bool) {
    let within = (SNAP_WITHIN * scale).round() as i32;
    let right_gap = area.0 + area.2 - (win.0 + win.2 - inset);
    let keep_right = right_gap < within || win.0 + new_w > area.0 + area.2;
    let x = if keep_right { win.0 + win.2 - new_w } else { win.0 };
    (x.clamp(area.0, (area.0 + area.2 - new_w).max(area.0)), keep_right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_keeps_the_ring_in_place_unless_docked_right() {
        // 屏幕右半边但没贴边（以前会跳到胶囊右端）：左边不动
        assert_eq!(fold_x((1300, 400, 236, 68), 68, FHD, 1.0, 6), (1300, false));
        // 贴在右边（看得见的胶囊离边 10px）：右边不动
        let docked = (1920 - 10 - 236 + 6, 400, 236, 68);
        assert_eq!(fold_x(docked, 68, FHD, 1.0, 6), (1920 - 10 - 68 + 6, true));
        // 展开：从圆点向右长；右边放不下就右边不动
        assert_eq!(fold_x((900, 400, 68, 68), 236, FHD, 1.0, 6), (900, false));
        assert_eq!(fold_x((1750, 400, 68, 68), 236, FHD, 1.0, 6), (1750 + 68 - 236, true));
        // 贴右边的胶囊折叠再展开，回到原来的位置
        let (x, _) = fold_x(docked, 68, FHD, 1.0, 6);
        assert_eq!(fold_x((x, 400, 68, 68), 236, FHD, 1.0, 6).0, docked.0);
        // 贴左边：左边不动
        assert_eq!(fold_x((4, 400, 236, 68), 68, FHD, 1.0, 6), (4, false));
        // 150% 缩放按比例算"贴边"
        let docked15 = (1920 - 15 - 354 + 9, 400, 354, 102);
        assert!(fold_x(docked15, 102, FHD, 1.5, 9).1);
    }

    const FHD: Rect = (0, 0, 1920, 1040);
    const RIGHT_4K: Rect = (1920, 0, 3840, 2100);

    #[test]
    fn relative_position_survives_a_different_monitor_and_scale() {
        // 贴在 1080p 屏右上角的胶囊（236×68 逻辑像素，缩放 1）
        let win = (1920 - 236 - 10, 10, 236, 68);
        let rel = rel_of(win, FHD);
        assert!(rel.0 > 0.99 && rel.1 < 0.02);
        // 换到 150% 的 4K 屏：窗口 354×102，仍在右上角、整个在屏内
        let (x, y) = pos_from_rel(rel, (354, 102), RIGHT_4K);
        assert!(x + 354 <= RIGHT_4K.0 + RIGHT_4K.2 && x > RIGHT_4K.0 + 3000);
        assert!(y >= 0 && y < 40);
    }

    #[test]
    fn snaps_only_when_close_to_an_edge() {
        // 离右边 15px（看得见的胶囊），缩放 1，透明边 6px → 贴到离边 10px
        let win = (1920 - 236 - 15 + 6, 300, 236, 68);
        let (x, y) = snap(win, FHD, 1.0, 6).unwrap();
        assert_eq!(x + 236 - 6, 1920 - 10);
        assert_eq!(y, 300);
        // 屏幕中间：不动
        assert_eq!(snap((800, 400, 236, 68), FHD, 1.0, 6), None);
        // 拖出了屏幕：拉回来
        let (x, _) = snap((1900, 400, 236, 68), FHD, 1.0, 6).unwrap();
        assert!(x + 236 <= 1920);
        // 150% 缩放：阈值和间距按比例放大
        let win = (1920 + 3840 - 354 - 30 + 9, 600, 354, 102);
        let (x, _) = snap(win, RIGHT_4K, 1.5, 9).unwrap();
        assert_eq!(x + 354 - 9, 1920 + 3840 - 15);
    }

    #[test]
    fn picks_the_monitor_under_the_window_or_the_nearest() {
        let areas = [FHD, RIGHT_4K];
        assert_eq!(pick_area((2500, 100, 236, 68), &areas), Some(1));
        assert_eq!(pick_area((100, 100, 236, 68), &areas), Some(0));
        // 显示器拔掉后留在半空的位置：取最近的
        assert_eq!(pick_area((-900, 100, 236, 68), &areas), Some(0));
    }
}
