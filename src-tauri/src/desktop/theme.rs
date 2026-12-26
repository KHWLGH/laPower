// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use std::borrow::Cow;

pub(super) struct Icons;
const ICONS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/icons.rs"));

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(name, _)| *name == path)
            .map(|(_, svg)| Cow::Borrowed(*svg)))
    }

    fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| (*name).into()).collect())
    }
}

pub(super) const SIGNALS: [&str; 8] = [
    "voltage", "current", "power", "temp", "dp", "dn", "cc1", "cc2",
];
pub(super) const LABELS: [&str; 8] = [
    "voltage",
    "current",
    "power",
    "temperature",
    "dp",
    "dn",
    "cc1",
    "cc2",
];
pub(super) const UNITS: [&str; 8] = ["V", "A", "W", "°C", "V", "V", "V", "V"];

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Plain,
    Flat,
    Primary,
    Selected,
    Danger,
    Disabled,
}

pub(super) fn active(on: bool) -> Kind {
    if on {
        Kind::Selected
    } else {
        Kind::Flat
    }
}

pub(super) fn enabled(on: bool, kind: Kind) -> Kind {
    if on {
        kind
    } else {
        Kind::Disabled
    }
}

pub(super) fn row() -> Div {
    div().flex().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn spacer() -> Div {
    div().flex_1().min_w_0()
}

#[derive(Clone, Copy)]
pub(super) struct Skin {
    pub scale: f32,
    pub dark: bool,
    pub bg: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub grid: Hsla,
    pub line: Hsla,
    pub muted: Hsla,
    pub text: Hsla,
    pub hot: Hsla,
    pub ink: Hsla,
    pub good: Hsla,
    pub danger: Hsla,
    pub hover: Hsla,
    pub colors: [Hsla; 8],
}

impl Skin {
    pub fn new(prefs: &Preferences, window: &Window) -> Self {
        let dark = match prefs.text("theme") {
            "dark" => true,
            "light" => false,
            _ => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        Self::palette(prefs, dark)
    }

    pub fn palette(prefs: &Preferences, dark: bool) -> Self {
        let color = |day, night| Hsla::from(rgb(if dark { night } else { day }));
        let colors = if dark {
            [
                0x48dbcb, 0xffba61, 0x94c1ff, 0xf692b0, 0x9ed771, 0x51b2ba, 0xc3a2ff, 0xe4d369,
            ]
        } else {
            [
                0x007f78, 0xc15e0d, 0x325fc0, 0xc03f6d, 0x4c861d, 0x137d9e, 0x8950bc, 0x987408,
            ]
        };
        let colors = std::array::from_fn(|i| {
            let custom = prefs.values["channelColors"][SIGNALS[i]]
                .as_str()
                .and_then(|s| s.strip_prefix('#'))
                .filter(|s| s.len() == 6)
                .and_then(|hex| u32::from_str_radix(hex, 16).ok());
            rgb(custom.unwrap_or(colors[i])).into()
        });
        Self {
            scale: (prefs.number("uiScalePercent") as f32 * 0.01).clamp(0.5, 2.),
            dark,
            bg: color(0xebece8, 0x101214),
            panel: color(0xfafbf8, 0x181b1e),
            raised: color(0xffffff, 0x22262a),
            grid: color(0xe7e9e4, 0x24292e),
            line: color(0xd5d9d2, 0x32383d),
            muted: color(0x616b69, 0x99a4ad),
            text: color(0x1d2929, 0xeff3f3),
            hot: color(0xe95714, 0xff8644),
            ink: color(0xffffff, 0x22180f),
            good: color(0x008269, 0x52dab3),
            danger: color(0xbf3341, 0xff727d),
            hover: color(0xe2e6df, 0x30363c),
            colors,
        }
    }

    pub fn p(self, value: f32) -> Pixels {
        px(value * self.scale)
    }

    pub fn icon(self, path: &'static str, size: f32) -> Svg {
        svg()
            .path(path)
            .flex_none()
            .size(self.p(size))
            .text_color(self.muted)
    }

    pub fn rule(self) -> Div {
        div()
            .flex_none()
            .w(px(1.))
            .h(self.p(18.))
            .mx(self.p(3.))
            .bg(self.line)
    }

    pub fn dot(self, color: Hsla) -> Div {
        div().flex_none().size(self.p(7.)).rounded_full().bg(color)
    }

    pub fn label(self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.p(12.))
            .text_color(self.muted)
            .child(text.into())
    }

    pub fn heading(self, text: impl Into<SharedString>) -> Div {
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(self.p(15.))
            .child(text.into())
    }

    pub fn toolbar(self) -> Div {
        row()
            .w_full()
            .flex_none()
            .min_h(self.p(45.))
            .px(self.p(11.))
            .py(self.p(7.))
            .gap(self.p(5.))
            .bg(self.panel)
            .border_b_1()
            .border_color(self.line)
    }

    pub fn button(
        self,
        id: impl Into<ElementId>,
        icon: &'static str,
        text: impl Into<SharedString>,
        kind: Kind,
    ) -> Stateful<Div> {
        let text = text.into();
        let (bg, fg, stroke) = match kind {
            Kind::Flat => (transparent_black(), self.text, transparent_black()),
            Kind::Plain => (self.raised, self.text, self.line),
            Kind::Primary => (self.hot, self.ink, self.hot),
            Kind::Selected => (self.hot.opacity(0.12), self.hot, self.hot.opacity(0.4)),
            Kind::Danger => (
                self.danger.opacity(0.08),
                self.danger,
                self.danger.opacity(0.42),
            ),
            Kind::Disabled => (
                self.bg.opacity(0.45),
                self.muted.opacity(0.62),
                self.line.opacity(0.68),
            ),
        };
        row()
            .id(id)
            .h(self.p(30.))
            .flex_none()
            .justify_center()
            .rounded(self.p(4.))
            .gap(self.p(6.))
            .px(self.p(if text.is_empty() { 6. } else { 10. }))
            .border_1()
            .border_color(stroke)
            .bg(bg)
            .text_color(fg)
            .text_size(self.p(13.))
            .whitespace_nowrap()
            .when(kind != Kind::Disabled, |b| {
                b.cursor_pointer()
                    .hover(move |b| {
                        if kind == Kind::Primary {
                            b.opacity(0.85)
                        } else {
                            b.bg(self.hover).text_color(self.text)
                        }
                    })
                    .active(|b| b.opacity(0.72))
            })
            .when(!icon.is_empty(), |b| {
                b.child(self.icon(icon, 16.).text_color(fg))
            })
            .when(!text.is_empty(), |b| b.child(text))
    }

    pub fn toggle(
        self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        on: bool,
    ) -> Stateful<Div> {
        row()
            .id(id)
            .flex_none()
            .cursor_pointer()
            .gap(self.p(7.))
            .py(self.p(4.))
            .hover(move |b| b.text_color(self.hot))
            .child(
                row()
                    .flex_none()
                    .w(self.p(26.))
                    .h(self.p(15.))
                    .px(self.p(3.))
                    .rounded_full()
                    .bg(if on { self.hot } else { self.line })
                    .when(on, |b| b.justify_end())
                    .child(div().size(self.p(9.)).rounded_full().bg(if on {
                        self.ink
                    } else {
                        self.muted
                    })),
            )
            .child(text.into())
    }
}

impl Desktop {
    pub(super) fn mono(&self) -> SharedString {
        let pref = self.prefs.text(if self.prefs.locale == "en" {
            "enMonoFont"
        } else {
            "latinFont"
        });
        if !pref.is_empty() {
            pref.to_owned().into()
        } else if cfg!(windows) {
            "Consolas".into()
        } else if cfg!(target_os = "macos") {
            "Menlo".into()
        } else {
            "monospace".into()
        }
    }

    pub(super) fn ui_font(&self) -> SharedString {
        let key = match self.prefs.locale {
            "ja" => "jaFont",
            "en" => "enUiFont",
            _ => "cjkFont",
        };
        let pref = self.prefs.text(key);
        if !pref.is_empty() {
            return pref.to_owned().into();
        }
        if cfg!(windows) {
            return match self.prefs.locale {
                "zh-CN" => "Microsoft YaHei UI",
                "zh-TW" => "Microsoft JhengHei UI",
                "ja" => "Yu Gothic UI",
                _ => "Segoe UI",
            }
            .into();
        }
        ".SystemUIFont".into()
    }
}
