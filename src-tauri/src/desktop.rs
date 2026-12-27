//! 两个窗口各自的偏好。旧 pinned 仍只管胶囊的系统置顶。
use crate::{placement::Rect, PANEL_SIZE};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Desktop {
    pub capsule_visible: bool,
    pub panel_pinned: bool,
    pub idle_minutes: u8,
    pub menu_percent: bool,
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            capsule_visible: true,
            panel_pinned: false,
            idle_minutes: 1,
            menu_percent: true,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    CapsuleVisible(bool),
    PanelPinned(bool),
    IdleMinutes(u8),
    MenuPercent(bool),
}

impl Desktop {
    pub fn change(&mut self, change: Change) -> Result<(), &'static str> {
        match change {
            Change::CapsuleVisible(v) => self.capsule_visible = v,
            Change::PanelPinned(v) => self.panel_pinned = v,
            Change::IdleMinutes(v @ (0 | 1 | 5)) => self.idle_minutes = v,
            Change::IdleMinutes(_) => return Err("无效的收起时间"),
            Change::MenuPercent(v) => self.menu_percent = v,
        }
        Ok(())
    }

    pub fn can_close(&self, generation: u64, current: u64) -> bool {
        generation == current && !self.panel_pinned && matches!(self.idle_minutes, 1 | 5)
    }
}

/// 图标可能在顶部菜单栏、底部任务栏、侧边或“隐藏的图标”弹窗里。
/// 有空间就沿着图标展开，面板和动画中心始终限制在所选工作区内。
pub fn tray_panel(area: Rect, icon: Rect, scale: f64) -> (Rect, bool, f64) {
    let (wx, wy, ww, wh) = area;
    let (ix, iy, iw, ih) = icon;
    let px = |n: f64| (n * scale).round() as i32;
    let gap = px(8.0);
    let w = px(PANEL_SIZE.0).min(ww - 2 * gap).max(1);
    let h = px(PANEL_SIZE.1).min(wh - 2 * gap).max(1);
    let cx = ix + iw / 2;
    let above = iy + ih / 2 >= wy + wh / 2;
    let x = (cx - w / 2).clamp(wx + gap, (wx + ww - w - gap).max(wx + gap));
    let y = if above { iy - gap - h } else { iy + ih + gap };
    let y = y.clamp(wy + gap, (wy + wh - h - gap).max(wy + gap));
    let anchor = (cx - x).clamp(0, w) as f64 / scale;
    ((x, y, w, h), above, anchor)
}

pub fn remaining(
    limits: &[crate::common::snapshot::Limit],
    alternate: bool,
    now: i64,
) -> Option<u8> {
    // 同 view.ts 的 pickLimits / headline。窗口隐藏时 WebKit 会暂停计时，重置时间由原生层核对。
    let duration = |l: &crate::common::snapshot::Limit| l.window_minutes.unwrap_or(0);
    let mut main = limits.iter().filter(|l| !l.id.starts_with("agy_pool_"));
    let primary = main.clone()
        .find(|l| duration(l) >= 10080 && !l.id.starts_with("seven_day_"))
        .or_else(|| {
            main.clone()
                .reduce(|a, b| if duration(b) > duration(a) { b } else { a })
        })?;
    let short = main
        .find(|l| !std::ptr::eq(*l, primary) && l.window_minutes.is_some_and(|m| m < 1440));
    let pct = |l: &crate::common::snapshot::Limit| {
        if l.resets_at_ms.is_some_and(|ms| ms <= now) {
            100
        } else {
            100 - l.used_percent.round().clamp(0.0, 100.0) as u8
        }
    };
    let a = pct(primary);
    Some(match short.map(pct) {
        None => a,
        Some(b) if alternate => a.max(b),
        Some(b) => a.min(b),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_pin_only_controls_capsule_and_preferences_round_trip() {
        for old in [true, false] {
            let mut s: crate::Settings = serde_json::from_value(
                serde_json::json!({"folded":true, "pinned":old, "schema":4}),
            )
            .unwrap();
            assert_eq!(s.desktop, Desktop::default());
            assert!(s.desktop.can_close(4, 4));
            assert!(!s.desktop.can_close(4, 5));
            for change in [
                Change::CapsuleVisible(false),
                Change::PanelPinned(true),
                Change::MenuPercent(false),
                Change::IdleMinutes(5),
            ] {
                s.desktop.change(change).unwrap();
            }
            let restored: crate::Settings =
                serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
            assert_eq!(restored.pinned, Some(old));
            assert!(restored.folded);
            assert_eq!(restored.desktop, s.desktop);
            assert!(!restored.desktop.can_close(4, 4));
            s.desktop.change(Change::PanelPinned(false)).unwrap();
            assert!(s.desktop.can_close(4, 4));
            assert!(s.desktop.change(Change::IdleMinutes(2)).is_err());
            s.desktop.change(Change::IdleMinutes(0)).unwrap();
            assert!(!s.desktop.can_close(4, 4));
        }
    }

    #[test]
    fn tray_stays_in_work_area_across_taskbars_scaling_and_small_screens() {
        for (area, icon, scale, above) in [
            ((0, 0, 1920, 1040), (1860, 1040, 24, 32), 1., true),
            ((-1440, 33, 1440, 813), (-72, 0, 24, 24), 1., false),
            ((1920, 0, 3840, 2100), (5480, 2100, 42, 46), 1.75, true),
            ((60, 0, 800, 600), (20, 0, 32, 32), 1.5, false),
            ((0, 0, 400, 280), (460, 400, 1, 1), 1., true),
        ] {
            let ((x, y, w, h), up, anchor) = tray_panel(area, icon, scale);
            assert_eq!(up, above);
            assert!(
                x >= area.0 && y >= area.1 && x + w <= area.0 + area.2 && y + h <= area.1 + area.3
            );
            assert!((0.0..=PANEL_SIZE.0).contains(&anchor));
        }
    }

    #[test]
    fn menu_uses_real_window_zero_and_resets_but_ignores_model_specific_limit() {
        let limit = |id: &str, m, used, reset| crate::common::snapshot::Limit {
            id: id.into(),
            label: String::new(),
            window_minutes: Some(m),
            used_percent: used,
            resets_at_ms: reset,
        };
        let limits = [
            limit("seven_day_special", 10080, 98., None),
            limit("weekly", 10080, 37.6, None),
            limit("short", 300, 100., Some(40)),
        ];
        assert_eq!(remaining(&[], false, 0), None);
        assert_eq!(remaining(&limits, false, 39), Some(0));
        assert_eq!(remaining(&limits, true, 39), Some(62));
        assert_eq!(remaining(&limits, false, 40), Some(62));
        assert_eq!(remaining(&limits, true, 40), Some(100));
    }
}
