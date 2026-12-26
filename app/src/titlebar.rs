// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! macOS 原生标题栏的双击行为。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DoubleClickAction {
    /// 「缩放」，以及 macOS 15 起的「填充」。
    Zoom,
    Minimize,
    /// 「不执行任何操作」。
    Ignore,
}

/// `AppleActionOnDoubleClick` 的取值为 Maximize（缩放）、Fill（填充）、Minimize 或 None；
/// 较早的系统只有布尔键 `AppleMiniaturizeOnDoubleClick`。都没有时系统默认缩放。
pub(crate) fn double_click_action(
    action: Option<&str>,
    legacy_minimize: bool,
) -> DoubleClickAction {
    match action {
        Some("Minimize") => DoubleClickAction::Minimize,
        Some("None") => DoubleClickAction::Ignore,
        Some(_) => DoubleClickAction::Zoom,
        None if legacy_minimize => DoubleClickAction::Minimize,
        None => DoubleClickAction::Zoom,
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn system_double_click_action() -> DoubleClickAction {
    use objc2_foundation::{NSString, NSUserDefaults};

    // 标准用户默认值的搜索列表包含 NSGlobalDomain，系统设置就写在那里。
    let defaults = NSUserDefaults::standardUserDefaults();
    let action = defaults
        .stringForKey(&NSString::from_str("AppleActionOnDoubleClick"))
        .map(|value| value.to_string());
    let legacy_minimize = defaults.boolForKey(&NSString::from_str("AppleMiniaturizeOnDoubleClick"));
    double_click_action(action.as_deref(), legacy_minimize)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn system_double_click_action() -> DoubleClickAction {
    double_click_action(None, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_follows_the_system_setting() {
        assert_eq!(
            double_click_action(Some("Maximize"), false),
            DoubleClickAction::Zoom
        );
        assert_eq!(
            double_click_action(Some("Fill"), false),
            DoubleClickAction::Zoom
        );
        assert_eq!(
            double_click_action(Some("Minimize"), false),
            DoubleClickAction::Minimize
        );
        assert_eq!(
            double_click_action(Some("None"), false),
            DoubleClickAction::Ignore
        );
    }

    #[test]
    fn the_current_setting_wins_over_the_legacy_key() {
        assert_eq!(
            double_click_action(Some("None"), true),
            DoubleClickAction::Ignore
        );
        assert_eq!(
            double_click_action(Some("Maximize"), true),
            DoubleClickAction::Zoom
        );
        assert_eq!(double_click_action(None, true), DoubleClickAction::Minimize);
        assert_eq!(double_click_action(None, false), DoubleClickAction::Zoom);
    }
}
