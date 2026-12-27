// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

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

pub(super) fn parse_color(value: &str) -> Option<Hsla> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(rgb(u32::from_str_radix(hex, 16).ok()?).into())
}

pub(super) fn color_hex(color: Hsla) -> String {
    let rgb = color.to_rgb();
    format!(
        "#{:02X}{:02X}{:02X}",
        (rgb.r * 255.).round() as u8,
        (rgb.g * 255.).round() as u8,
        (rgb.b * 255.).round() as u8,
    )
}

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

/// Capture the actual rect after GPUI lays out, scales and scrolls a control.
pub(super) fn measure_bounds(bounds: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |rect, _, _| bounds.set(rect), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

#[derive(Clone, Copy)]
pub(super) struct Skin {
    pub scale: f32,
    pub dark: bool,
    pub bg: Hsla,
    pub panel: Hsla,
    pub surface: Hsla,
    pub tint: Hsla,
    pub faint: Hsla,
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
                0x70abff, 0x36d7b3, 0xffb45c, 0xfb80a9, 0xc5a3ff, 0x4bcbe9, 0xafd570, 0xe7cd61,
            ]
        } else {
            [
                0x2667da, 0x008573, 0xc06a08, 0xd03768, 0x8954cc, 0x0684a2, 0x548216, 0x9c7800,
            ]
        };
        let colors = std::array::from_fn(|i| {
            prefs.values["channelColors"][SIGNALS[i]]
                .as_str()
                .and_then(parse_color)
                .unwrap_or_else(|| rgb(colors[i]).into())
        });
        Self {
            scale: (prefs.number("uiScalePercent") as f32 * 0.01).clamp(0.5, 2.),
            dark,
            bg: color(0xf0f3f8, 0x0e121b),
            surface: color(0xffffff, 0x202839),
            panel: color(0xf8f9fc, 0x1c2332),
            raised: color(0xffffff, 0x161d2a),
            grid: color(0xedf0f6, 0x242e40),
            line: color(0xdce2ed, 0x303b50),
            muted: color(0x596780, 0xa6b2ca),
            faint: color(0x8a96ad, 0x75829b),
            text: color(0x18233b, 0xe9eef9),
            hot: color(0x4a54d6, 0x9ba9ff),
            ink: color(0xffffff, 0x111832),
            tint: color(0xebedff, 0x2a345b),
            good: color(0x008666, 0x45d4ab),
            danger: color(0xd03550, 0xff7890),
            hover: color(0xeff2f9, 0x293449),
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

    pub fn chevron(self, expanded: bool) -> Svg {
        self.icon("chevron-down", 14.).when(expanded, |icon| {
            icon.text_color(self.hot)
                .with_transformation(Transformation::rotate(radians(std::f32::consts::PI)))
        })
    }

    pub fn card(self) -> Div {
        col()
            .bg(self.raised)
            .border_1()
            .border_color(self.line)
            .rounded(self.p(11.))
            .overflow_hidden()
    }

    pub fn empty_icon(self, icon: &'static str) -> Div {
        row()
            .justify_center()
            .size(self.p(54.))
            .rounded(self.p(16.))
            .bg(self.tint)
            .child(self.icon(icon, 31.).text_color(self.hot))
    }

    pub fn badge(self, text: impl Into<SharedString>, color: Hsla) -> Div {
        row()
            .flex_none()
            .gap(self.p(5.))
            .px(self.p(8.))
            .h(self.p(22.))
            .rounded(self.p(6.))
            .bg(color.opacity(if self.dark { 0.14 } else { 0.09 }))
            .text_color(color)
            .text_size(self.p(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(text.into())
    }

    pub fn rule(self) -> Div {
        div()
            .flex_none()
            .w(px(1.))
            .h(self.p(18.))
            .mx(self.p(5.))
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
            .min_h(self.p(49.))
            .px(self.p(14.))
            .py(self.p(8.))
            .gap(self.p(5.))
            .bg(self.raised)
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
            Kind::Selected => (self.tint, self.hot, transparent_black()),
            Kind::Danger => (self.danger.opacity(0.10), self.danger, transparent_black()),
            Kind::Disabled => (transparent_black(), self.faint, transparent_black()),
        };
        row()
            .id(id)
            .h(self.p(32.))
            .flex_none()
            .justify_center()
            .rounded(self.p(7.))
            .gap(self.p(7.))
            .px(self.p(if text.is_empty() { 7. } else { 11. }))
            .border_1()
            .border_color(stroke)
            .bg(bg)
            .text_color(fg)
            .text_size(self.p(13.))
            .whitespace_nowrap()
            .when(kind != Kind::Disabled, |b| {
                b.cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |b| {
                        b.border_color(if kind == Kind::Primary {
                            self.text
                        } else {
                            self.hot
                        })
                    })
                    .hover(move |b| match kind {
                        Kind::Primary => b.opacity(0.88),
                        Kind::Selected => b.text_color(self.hot),
                        Kind::Danger => b.bg(self.danger.opacity(0.17)),
                        Kind::Plain => b.border_color(self.faint).bg(self.hover),
                        _ => b.bg(self.hover),
                    })
                    .active(|b| b.opacity(0.72))
            })
            .when(!icon.is_empty(), |b| {
                b.child(self.icon(icon, 17.).text_color(fg))
            })
            .when(!text.is_empty(), |b| b.child(text))
    }

    pub fn segments(self) -> Div {
        row()
            .p(self.p(3.))
            .bg(self.hover)
            .rounded(self.p(8.))
            .gap(self.p(2.))
    }

    pub fn segment(self, id: &'static str, label: String, selected: bool) -> Stateful<Div> {
        self.button(id, "", label, active(selected))
            .h(self.p(27.))
            .min_w(self.p(68.))
            .rounded(self.p(6.))
            .text_color(if selected { self.hot } else { self.muted })
            .when(selected, |b| {
                b.bg(self.surface)
                    .shadow_sm()
                    .font_weight(FontWeight::SEMIBOLD)
            })
    }

    pub fn toggle(
        self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        on: bool,
    ) -> Stateful<Div> {
        let text = text.into();
        row()
            .id(id)
            .flex_none()
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .rounded(self.p(6.))
            .px(self.p(3.))
            .focus_visible(move |b| b.bg(self.tint).text_color(self.hot))
            .gap(self.p(8.))
            .py(self.p(4.))
            .hover(move |b| b.text_color(self.hot))
            .child(
                row()
                    .flex_none()
                    .w(self.p(30.))
                    .h(self.p(18.))
                    .px(self.p(3.))
                    .rounded_full()
                    .bg(if on { self.hot } else { self.faint })
                    .when(on, |b| b.justify_end())
                    .child(div().size(self.p(12.)).rounded_full().bg(if on {
                        self.ink
                    } else {
                        self.surface
                    })),
            )
            .when(!text.is_empty(), |b| b.child(text))
    }
}

pub(super) fn default_mono(window: &Window) -> SharedString {
    if cfg!(windows) {
        let system = window.text_system();
        let preferred = font("Cascadia Mono");
        if system
            .get_font_for_id(system.resolve_font(&preferred))
            .is_some_and(|resolved| resolved.family == preferred.family)
        {
            return preferred.family;
        }
        "Consolas".into()
    } else if cfg!(target_os = "macos") {
        "Menlo".into()
    } else {
        "monospace".into()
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
        } else {
            self.default_mono.clone()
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
