// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::OnceLock;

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

/// Composite a translucent `Hsla` color over an opaque `Hsla` background (e.g. for opaque report hex palettes).
pub(super) fn blend_over(fg: Hsla, bg: Hsla) -> Hsla {
    let f = fg.to_rgb();
    let b = bg.to_rgb();
    let a = fg.a.clamp(0., 1.);
    Rgba {
        r: f.r * a + b.r * (1. - a),
        g: f.g * a + b.g * (1. - a),
        b: f.b * a + b.b * (1. - a),
        a: 1.,
    }
    .into()
}

/// Shared OpenType feature set enabling tabular lining numerals and slashed zero.
pub(super) fn tabular_features() -> FontFeatures {
    static TABULAR: OnceLock<FontFeatures> = OnceLock::new();
    TABULAR
        .get_or_init(|| FontFeatures(Arc::new(vec![("tnum".into(), 1), ("zero".into(), 1)])))
        .clone()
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
#[allow(dead_code)]
pub(super) struct Skin {
    pub scale: f32,
    pub dark: bool,
    // Monotonic true-neutral Carbon/Graphite (dark) & Studio Paper (light) surface tiers
    pub plot_bg: Hsla,
    pub bg: Hsla,
    pub chrome: Hsla,
    pub panel: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub hover: Hsla,
    // Translucent alpha hairlines & gridlines
    pub grid: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    // Foreground typography hierarchy (`ink` and `text` are identical primary foregrounds)
    pub ink: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    // Calm, restrained accent
    pub hot: Hsla,
    pub tint: Hsla,
    pub on_accent: Hsla,
    // Decoupled semantic status tokens
    pub ok: Hsla,
    pub good: Hsla,
    pub live: Hsla,
    pub warn: Hsla,
    pub danger: Hsla,
    pub rec: Hsla,
    // Perceptually calibrated 8-channel signal palette (V, I, P, T, D+, D-, CC1, CC2)
    pub colors: [Hsla; 8],
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SkinKey {
    dark: bool,
    scale_bits: u32,
    wallpaper: bool,
}

impl Skin {
    /// Returns a fast cache key when default channel colors are active; returns
    /// `None` when custom `channelColors` overrides are present so edits apply immediately.
    pub fn cache_key(prefs: &Preferences, window: &Window, wallpaper: bool) -> Option<SkinKey> {
        if prefs
            .values
            .get("channelColors")
            .and_then(serde_json::Value::as_object)
            .is_some_and(|map| !map.is_empty())
        {
            return None;
        }
        let dark = match prefs.text("theme") {
            "dark" => true,
            "light" => false,
            _ => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let scale = (prefs.number("uiScalePercent") as f32 * 0.01).clamp(0.5, 2.);
        Some(SkinKey {
            dark,
            scale_bits: scale.to_bits(),
            wallpaper,
        })
    }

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
                0xf2b84b, 0x38d2e0, 0xf26d5b, 0xc084fc, 0x4ade80, 0x60a5fa, 0xfbbf24, 0xf472b6,
            ]
        } else {
            [
                0xb56b00, 0x087f8c, 0xc84b31, 0x8a4baf, 0x1f8a4c, 0x2b6cb0, 0x9a6700, 0xb83280,
            ]
        };
        let colors = std::array::from_fn(|i| {
            prefs.values["channelColors"][SIGNALS[i]]
                .as_str()
                .and_then(parse_color)
                .unwrap_or_else(|| rgb(colors[i]).into())
        });
        let ink = color(0x18181b, 0xececef);
        let ok = color(0x15803d, 0x30c482);
        let danger = color(0xdc2626, 0xf05664);
        let (grid, line, line_strong, tint) = if dark {
            (
                hsla(0., 0., 1., 0.045),
                hsla(0., 0., 1., 0.08),
                hsla(0., 0., 1., 0.14),
                hsla(217. / 360., 0.84, 0.64, 0.13),
            )
        } else {
            (
                hsla(0., 0., 0., 0.05),
                hsla(0., 0., 0., 0.08),
                hsla(0., 0., 0., 0.14),
                hsla(217. / 360., 0.78, 0.45, 0.09),
            )
        };
        Self {
            scale: (prefs.number("uiScalePercent") as f32 * 0.01).clamp(0.5, 2.),
            dark,
            plot_bg: color(0xfbfbfc, 0x111113),
            bg: color(0xf2f2f4, 0x161618),
            chrome: color(0xf7f7f8, 0x1a1a1d),
            panel: color(0xffffff, 0x1e1e21),
            surface: color(0xf5f5f7, 0x252529),
            raised: color(0xffffff, 0x2c2c31),
            hover: color(0xebebef, 0x333339),
            grid,
            line,
            line_strong,
            ink,
            text: ink,
            muted: color(0x63636b, 0x96969e),
            faint: color(0x9898a1, 0x63636c),
            hot: color(0x1b60cc, 0x5590f0),
            tint,
            on_accent: rgb(0xffffff).into(),
            ok,
            good: ok,
            live: ok,
            warn: color(0xb45309, 0xe5a00d),
            danger,
            rec: danger,
            colors,
        }
    }

    /// Adapt surface opacity cleanly when a custom wallpaper image is active.
    /// Translucent alpha hairlines (`grid`/`line`/`line_strong`) blend naturally without change.
    pub fn with_wallpaper(mut self) -> Self {
        self.chrome = self.chrome.opacity(if self.dark { 0.88 } else { 0.90 });
        self.panel = self.panel.opacity(if self.dark { 0.86 } else { 0.89 });
        self.plot_bg = self.plot_bg.opacity(if self.dark { 0.88 } else { 0.92 });
        self.surface = self.surface.opacity(if self.dark { 0.90 } else { 0.92 });
        self.raised = self.raised.opacity(if self.dark { 0.96 } else { 0.97 });
        self
    }

    pub fn p(self, value: f32) -> Pixels {
        px(value * self.scale)
    }

    #[allow(dead_code)]
    pub fn tabular_features(self) -> FontFeatures {
        tabular_features()
    }

    pub fn icon(self, path: &'static str, size: f32) -> Svg {
        svg()
            .path(path)
            .flex_none()
            .size(self.p(size))
            .text_color(self.muted)
    }

    pub fn chevron(self, expanded: bool) -> Svg {
        self.icon("chevron-down", 13.).when(expanded, |icon| {
            icon.text_color(self.ink)
                .with_transformation(Transformation::rotate(radians(std::f32::consts::PI)))
        })
    }

    /// Quiet grouped surface (8px radius, translucent hairline).
    pub fn card(self) -> Div {
        col()
            .bg(self.panel)
            .border_1()
            .border_color(self.line)
            .rounded(self.p(8.))
            .overflow_hidden()
    }

    /// Flush docked workspace pane separated from siblings by 1px translucent hairlines.
    #[allow(dead_code)]
    pub fn dock_panel(self) -> Div {
        col().bg(self.panel).overflow_hidden()
    }

    #[allow(dead_code)]
    pub fn hairline_v(self) -> Div {
        div().flex_none().w(px(1.)).h_full().bg(self.line)
    }

    #[allow(dead_code)]
    pub fn hairline_h(self) -> Div {
        div().flex_none().h(px(1.)).w_full().bg(self.line)
    }

    /// Clean macOS/Linear-style inset row divider inside grouped lists and readout rails.
    #[allow(dead_code)]
    pub fn inset_divider(self) -> Div {
        div().flex_none().h(px(1.)).mx(self.p(14.)).bg(self.grid)
    }

    #[allow(dead_code)]
    pub fn empty_icon(self, icon: &'static str) -> Div {
        row()
            .justify_center()
            .child(self.icon(icon, 20.).text_color(self.faint))
    }

    /// Quiet borderless soft badge (subtle translucent tint, no heavy colored box outline).
    pub fn badge(self, text: impl Into<SharedString>, color: Hsla) -> Div {
        row()
            .flex_none()
            .gap(self.p(4.))
            .px(self.p(6.))
            .h(self.p(19.))
            .rounded(self.p(4.))
            .bg(color.opacity(if self.dark { 0.11 } else { 0.09 }))
            .text_color(color)
            .text_size(self.p(11.5))
            .font_weight(FontWeight::MEDIUM)
            .child(text.into())
    }

    pub fn rule(self) -> Div {
        div()
            .flex_none()
            .w(px(1.))
            .h(self.p(15.))
            .mx(self.p(4.))
            .bg(self.line)
    }

    pub fn dot(self, color: Hsla) -> Div {
        div().flex_none().size(self.p(6.)).rounded_full().bg(color)
    }

    pub fn label(self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.p(12.))
            .text_color(self.muted)
            .child(text.into())
    }

    #[allow(dead_code)]
    pub fn section_label(self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(self.p(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.muted)
            .child(text.into())
    }

    pub fn heading(self, text: impl Into<SharedString>) -> Div {
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(self.p(14.))
            .text_color(self.ink)
            .child(text.into())
    }

    pub fn toolbar(self) -> Div {
        row()
            .w_full()
            .flex_none()
            .min_h(self.p(38.))
            .px(self.p(10.))
            .py(self.p(4.))
            .gap(self.p(4.))
            .bg(self.chrome)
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
            Kind::Flat => (transparent_black(), self.ink, transparent_black()),
            Kind::Plain => (self.surface, self.ink, self.line),
            Kind::Primary => (self.hot, self.on_accent, transparent_black()),
            Kind::Selected => (self.tint, self.hot, transparent_black()),
            Kind::Danger => (
                self.danger.opacity(if self.dark { 0.13 } else { 0.09 }),
                self.danger,
                transparent_black(),
            ),
            Kind::Disabled => (transparent_black(), self.faint, transparent_black()),
        };
        row()
            .id(id)
            .h(self.p(28.))
            .flex_none()
            .justify_center()
            .rounded(self.p(5.))
            .gap(self.p(6.))
            .px(self.p(if text.is_empty() { 6. } else { 9. }))
            .border_1()
            .border_color(stroke)
            .bg(bg)
            .text_color(fg)
            .text_size(self.p(12.5))
            .whitespace_nowrap()
            .when(kind != Kind::Disabled, |b| {
                b.cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |b| {
                        b.border_color(if kind == Kind::Primary {
                            self.ink
                        } else {
                            self.hot
                        })
                    })
                    .hover(move |b| match kind {
                        Kind::Primary => b.opacity(0.90),
                        Kind::Selected => b.text_color(self.hot),
                        Kind::Danger => {
                            b.bg(self.danger.opacity(if self.dark { 0.20 } else { 0.15 }))
                        }
                        Kind::Plain => b.border_color(self.line_strong).bg(self.hover),
                        _ => b.bg(self.hover),
                    })
                    .active(|b| b.opacity(0.76))
            })
            .when(!icon.is_empty(), |b| {
                b.child(self.icon(icon, 15.).text_color(fg))
            })
            .when(!text.is_empty(), |b| b.child(text))
    }

    /// Recessed track for segmented switch controls.
    pub fn segments(self) -> Div {
        row()
            .p(self.p(2.))
            .bg(self.bg)
            .border_1()
            .border_color(self.line)
            .rounded(self.p(6.))
            .gap(self.p(2.))
    }

    /// Segment option with quiet elevated `raised` pill in both themes.
    pub fn segment(self, id: &'static str, label: String, selected: bool) -> Stateful<Div> {
        row()
            .id(id)
            .flex_none()
            .justify_center()
            .h(self.p(24.))
            .min_w(self.p(60.))
            .px(self.p(9.))
            .rounded(self.p(4.))
            .border_1()
            .border_color(if selected {
                self.line_strong
            } else {
                transparent_black()
            })
            .bg(if selected {
                self.raised
            } else {
                transparent_black()
            })
            .text_color(if selected { self.ink } else { self.muted })
            .text_size(self.p(12.))
            .font_weight(if selected {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .whitespace_nowrap()
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .focus_visible(move |b| b.border_color(self.hot))
            .when(selected, |b| b.hover(move |b| b.text_color(self.ink)))
            .when(!selected, |b| {
                b.hover(move |b| b.text_color(self.ink).bg(self.hover))
            })
            .active(|b| b.opacity(0.78))
            .child(label)
    }

    /// Shorthand alias for [`Skin::segment`].
    #[allow(dead_code)]
    pub fn seg(self, id: &'static str, label: String, selected: bool) -> Stateful<Div> {
        self.segment(id, label, selected)
    }

    /// Ghost/quiet toolbar toggle chip with explicit `enabled` state:
    /// when disabled, omits pointer cursor, focusability, hover, and active styles.
    #[allow(dead_code)]
    pub(super) fn toggle_chip_when(
        self,
        id: impl Into<ElementId>,
        icon: impl Into<Option<&'static str>>,
        text: impl Into<SharedString>,
        on: bool,
        enabled: bool,
    ) -> Stateful<Div> {
        let icon = icon.into().unwrap_or("");
        let text = text.into();
        let active_bg = if self.dark { self.surface } else { self.hover };
        let fg = if !enabled {
            self.faint
        } else if on {
            self.ink
        } else {
            self.muted
        };
        let indicator = if !enabled {
            self.faint
        } else if on {
            self.hot
        } else {
            self.muted
        };
        row()
            .id(id)
            .flex_none()
            .h(self.p(26.))
            .px(self.p(8.))
            .gap(self.p(6.))
            .rounded(self.p(5.))
            .border_1()
            .border_color(transparent_black())
            .bg(if enabled && on {
                active_bg
            } else {
                transparent_black()
            })
            .text_color(fg)
            .text_size(self.p(12.))
            .font_weight(if enabled && on {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .whitespace_nowrap()
            .when(enabled, |b| {
                b.cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |b| b.border_color(self.hot))
                    .hover(move |b| {
                        if on {
                            b.bg(self.hover)
                        } else {
                            b.bg(self.hover).text_color(self.ink)
                        }
                    })
                    .active(|b| b.opacity(0.78))
            })
            .when(!icon.is_empty(), |b| {
                b.child(self.icon(icon, 14.).text_color(indicator))
            })
            .when(icon.is_empty(), |b| {
                b.child(
                    div()
                        .flex_none()
                        .size(self.p(5.))
                        .rounded_full()
                        .bg(if !enabled {
                            self.faint.opacity(0.55)
                        } else if on {
                            self.hot
                        } else {
                            self.faint.opacity(0.65)
                        }),
                )
            })
            .when(!text.is_empty(), |b| b.child(text))
    }

    /// Ghost/quiet toolbar toggle chip: delegates to [`Skin::toggle_chip_when`] with `enabled = true`.
    #[allow(dead_code)]
    pub fn toggle_chip(
        self,
        id: impl Into<ElementId>,
        icon: &'static str,
        text: impl Into<SharedString>,
        on: bool,
    ) -> Stateful<Div> {
        self.toggle_chip_when(id, icon, text, on, true)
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
            .rounded(self.p(5.))
            .px(self.p(3.))
            .focus_visible(move |b| b.bg(self.tint).text_color(self.hot))
            .gap(self.p(8.))
            .py(self.p(3.))
            .hover(move |b| b.text_color(self.hot))
            .child(
                row()
                    .flex_none()
                    .w(self.p(28.))
                    .h(self.p(16.))
                    .px(self.p(2.))
                    .rounded_full()
                    .bg(if on { self.hot } else { self.line_strong })
                    .when(on, |b| b.justify_end())
                    .child(div().size(self.p(12.)).rounded_full().bg(if on {
                        self.on_accent
                    } else {
                        self.raised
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

    #[allow(dead_code)]
    pub(super) fn mono_font(&self) -> Font {
        Font {
            features: tabular_features(),
            ..font(self.mono())
        }
    }

    /// Monospace numeric container with OpenType tabular figures (`tnum`, `zero`).
    #[allow(dead_code)]
    pub(super) fn num(&self, text: impl Into<SharedString>) -> Div {
        div()
            .font_family(self.mono())
            .font_features(tabular_features())
            .child(text.into())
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
