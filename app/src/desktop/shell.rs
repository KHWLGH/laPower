// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use menu::OptionRow;
use std::sync::LazyLock;

pub(super) static APP_ICON: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let mut icon = image::load_from_memory(include_bytes!("../../icons/128x128@2x.png"))
        .expect("built-in application icon")
        .into_rgba8();
    for pixel in icon.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([image::Frame::new(icon)]))
});

pub(super) const SHORTCUTS: [(&str, &str); 6] = [
    ("record", "shortcutRecord"),
    ("mark", "addMarker"),
    ("import", "import"),
    ("export", "export"),
    ("exportBoth", "exportBoth"),
    ("clear", "clear"),
];

pub(super) fn duration(seconds: f64) -> String {
    let tenths = (seconds * 10.).round() as u64;
    format!(
        "{:02}:{:02}:{:02}.{}",
        tenths / 36000,
        tenths / 600 % 60,
        tenths / 10 % 60,
        tenths % 10
    )
}

pub(super) fn frequency(interval: u64) -> String {
    let rate = format!("{:.4}", 1000. / interval as f64);
    format!("{} Hz", rate.trim_end_matches('0').trim_end_matches('.'))
}

pub(super) fn time_label(data: &Recording, x: f64, wall: bool) -> String {
    if wall {
        if let Some(index) = data.nearest(x) {
            let p = data.at(index);
            if p.wall_ms.is_finite() && p.wall_ms > 0. {
                let ms = (p.wall_ms + (x - p.x) * 1000.).round() as i64;
                if let Some(dt) = chrono::DateTime::from_timestamp_millis(ms) {
                    return dt
                        .with_timezone(&chrono::Local)
                        .format("%H:%M:%S%.3f")
                        .to_string();
                }
            }
        }
    }
    duration(x)
}

fn binding(key: &Keystroke) -> Option<String> {
    let mods = key.modifiers;
    let cmd = if cfg!(target_os = "macos") {
        mods.platform
    } else {
        mods.control
    };
    if (cfg!(target_os = "macos") && mods.control) || (!cfg!(target_os = "macos") && mods.platform)
    {
        return None;
    }
    let name = key.key.to_ascii_uppercase();
    if !(name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric()
        || name
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n)))
    {
        return None;
    }
    let mut text = String::new();
    if cmd {
        text.push_str("Mod+");
    }
    if mods.alt {
        text.push_str("Alt+");
    }
    if mods.shift {
        text.push_str("Shift+");
    }
    text.push_str(&name);
    Some(text)
}

#[derive(Clone, Copy, PartialEq)]
struct TipTheme {
    bg: Hsla,
    border: Hsla,
    ink: Hsla,
}

impl Global for TipTheme {}

type TipKey = (&'static std::panic::Location<'static>, u32);

#[derive(Default)]
struct TipRegistry {
    frame: u64,
    counts: std::collections::HashMap<&'static std::panic::Location<'static>, u32>,
    entries: std::collections::HashMap<TipKey, (u64, SharedString)>,
}

thread_local! {
    static TIPS: std::cell::RefCell<TipRegistry> =
        std::cell::RefCell::new(TipRegistry::default());
}

pub(super) fn sync_tip_theme(s: Skin, cx: &mut App) {
    TIPS.with(|tips| {
        let mut tips = tips.borrow_mut();
        tips.frame = tips.frame.wrapping_add(1);
        tips.counts.clear();
        if tips.entries.len() > 256 {
            let frame = tips.frame;
            tips.entries
                .retain(|_, (seen, _)| frame.wrapping_sub(*seen) < 64);
        }
    });
    let next = TipTheme {
        bg: s.raised,
        border: s.line_strong,
        ink: s.ink,
    };
    if cx.try_global::<TipTheme>().is_some_and(|cur| *cur == next) {
        return;
    }
    cx.set_global(next);
}

struct Tip {
    key: TipKey,
    fallback: SharedString,
}

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let unit = window.rem_size() / 16.;
        let theme = cx.try_global::<TipTheme>().copied().unwrap_or_else(|| {
            let dark = matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            );
            TipTheme {
                bg: rgb(if dark { 0x2c2c31 } else { 0xffffff }).into(),
                border: if dark {
                    hsla(0., 0., 1., 0.14)
                } else {
                    hsla(0., 0., 0., 0.14)
                },
                ink: rgb(if dark { 0xececef } else { 0x18181b }).into(),
            }
        });
        let text = TIPS.with(|tips| {
            tips.borrow()
                .entries
                .get(&self.key)
                .map(|(_, text)| text.clone())
                .unwrap_or_else(|| self.fallback.clone())
        });
        div()
            .text_size(unit * 11.5)
            .line_height(relative(1.38))
            .text_color(theme.ink)
            .px(unit * 8.)
            .py(unit * 5.)
            .max_w((unit * 340.).min(window.viewport_size().width - unit * 24.))
            .bg(theme.bg)
            .border_1()
            .border_color(theme.border)
            .rounded(unit * 5.)
            .shadow_md()
            .child(text)
    }
}

#[track_caller]
pub(super) fn tip(message: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let caller = std::panic::Location::caller();
    let (key, fallback) = TIPS.with(|tips| {
        let mut tips = tips.borrow_mut();
        let occ = tips.counts.entry(caller).or_insert(0);
        let key = (caller, *occ);
        *occ += 1;
        let frame = tips.frame;
        let shared = match tips.entries.get_mut(&key) {
            Some(entry) => {
                entry.0 = frame;
                if entry.1.as_ref() != message.as_str() {
                    entry.1 = message.into();
                }
                entry.1.clone()
            }
            None => {
                let shared: SharedString = message.into();
                tips.entries.insert(key, (frame, shared.clone()));
                shared
            }
        };
        (key, shared)
    });
    move |_, cx| {
        let fallback = fallback.clone();
        cx.new(|_| Tip { key, fallback }).into()
    }
}

impl Desktop {
    fn device_menu(&mut self, anchor: Bounds<Pixels>, cx: &mut Context<Self>) {
        let mut items = self
            .connection
            .devices
            .iter()
            .map(|device| OptionRow::from(device.display_name.clone()))
            .collect::<Vec<_>>();
        let selected = (!items.is_empty()).then_some(self.connection.selected);
        if items.is_empty() {
            items.push(OptionRow {
                enabled: false,
                ..self
                    .t("noDevice")
                    .trim_matches(['-', ' '])
                    .to_owned()
                    .into()
            });
        }
        let refresh = items.len();
        items.push(OptionRow {
            icon: "arrow-clockwise",
            ..self.t("refreshDevices").into()
        });
        self.show_menu(
            "device-menu",
            anchor,
            items,
            selected,
            cx,
            move |this, i, cx| {
                if i == refresh {
                    this.refresh_devices(cx);
                } else if !this.connection.connected() && i < this.connection.devices.len() {
                    this.connection.selected = i;
                }
            },
        );
    }

    pub(super) fn titlebar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let compact = self.size.width
            < if self.prefs.locale == "en" {
                980.
            } else {
                895.
            };
        let mini = self.size.width < 690.;
        let connected = self.connection.connected();
        let available = !connected && !self.connection.busy && !self.connection.scanning;
        let expanded = self.menu.as_ref().is_some_and(|m| m.id == "device-menu");
        let status = if connected { s.live } else { s.faint };
        let device = self
            .connection
            .device()
            .map(|d| d.display_name.clone())
            .unwrap_or_else(|| {
                if self.connection.scanning {
                    "…".into()
                } else {
                    self.t("noDevice").trim_matches(['-', ' ']).into()
                }
            });
        let pages = [
            (Page::Monitor, "monitor", "wave"),
            (Page::Pd, "pdAnalysis", "flash"),
            (Page::Protocol, "protocolControl", "options"),
        ];
        let height = if cfg!(target_os = "macos") {
            px(40.).max(s.p(40.))
        } else {
            s.p(40.)
        };
        let pad_left = if cfg!(target_os = "macos") {
            px(78.).max(s.p(78.))
        } else {
            s.p(if mini { 4. } else { 10. })
        };
        let mut bar = row()
            .flex_none()
            .h(height)
            .w_full()
            .bg(s.chrome)
            .border_b_1()
            .border_color(s.line)
            .pl(pad_left)
            .gap(s.p(if mini { 1. } else { 2. }));
        for (page, key, icon) in pages {
            let selected = self.page == page;
            let active_bg = if s.dark { s.surface } else { s.raised };
            bar = bar.child(
                row()
                    .id(key)
                    .flex_none()
                    .gap(s.p(6.))
                    .px(s.p(if compact { 8. } else { 10. }))
                    .h(s.p(28.))
                    .rounded(s.p(5.))
                    .border_1()
                    .border_color(if selected {
                        if s.dark {
                            s.line
                        } else {
                            s.line_strong
                        }
                    } else {
                        transparent_black()
                    })
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_size(s.p(12.5))
                    .text_color(if selected { s.ink } else { s.muted })
                    .when(selected, |b| b.bg(active_bg))
                    .when(!selected, |b| {
                        b.hover(move |b| b.bg(s.hover).text_color(s.ink))
                    })
                    .focus_visible(move |b| b.border_color(s.hot))
                    .child(
                        s.icon(icon, 14.5)
                            .text_color(if selected { s.ink } else { s.muted }),
                    )
                    .when(!compact || (selected && !mini), |b| b.child(self.t(key)))
                    .tooltip(tip(self.t(key)))
                    .on_click(cx.listener(move |this, _, w, cx| this.navigate(page, w, cx))),
            );
        }
        bar = bar
            .child(
                spacer()
                    .min_w(s.p(if mini { 6. } else { 28. }))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag)
                    .when(!cfg!(windows), |b| {
                        b.on_mouse_down(MouseButton::Left, |e, w, _| {
                            if e.click_count == 2 {
                                use crate::titlebar::{
                                    system_double_click_action, DoubleClickAction,
                                };
                                match system_double_click_action() {
                                    DoubleClickAction::Zoom => w.zoom_window(),
                                    DoubleClickAction::Minimize => w.minimize_window(),
                                    DoubleClickAction::Ignore => {}
                                }
                            } else {
                                w.start_window_move();
                            }
                        })
                    }),
            )
            .child(
                row()
                    .id("device-menu")
                    .min_w_0()
                    .max_w(s.p(if compact { 164. } else { 260. }))
                    .gap(s.p(7.))
                    .px(s.p(9.))
                    .h(s.p(26.))
                    .rounded(s.p(5.))
                    .bg(s.surface)
                    .border_1()
                    .border_color(if expanded { s.hot } else { s.line })
                    .text_size(s.p(12.))
                    .tooltip(tip(if connected {
                        device.clone()
                    } else {
                        self.t("selectDevice")
                    }))
                    .when(available, |b| {
                        b.cursor_pointer()
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(move |b| b.border_color(s.hot))
                            .hover(move |b| b.bg(s.hover).border_color(s.line_strong))
                            .on_popup(cx, Self::device_menu)
                    })
                    .child(s.dot(status))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(if connected { s.ink } else { s.muted })
                            .child(device),
                    )
                    .when(!connected, |b| b.child(s.chevron(expanded))),
            )
            .child(
                s.button(
                    "scan",
                    "arrow-clockwise",
                    "",
                    enabled(available, Kind::Flat),
                )
                .h(s.p(26.))
                .tooltip(tip(self.t("refreshDevices")))
                .on_click(cx.listener(|this, _, _, cx| this.refresh_devices(cx))),
            )
            .child(
                s.button("device-info", "info", "", Kind::Flat)
                    .h(s.p(26.))
                    .tooltip(tip(self.t("deviceInfo")))
                    .flyout(Panel::Info, cx),
            )
            .child(
                s.button(
                    "connect",
                    if connected {
                        "plug-disconnected"
                    } else {
                        "plug-connected"
                    },
                    if mini {
                        String::new()
                    } else if self.connection.busy {
                        "…".into()
                    } else {
                        self.t(if connected { "disconnect" } else { "connect" })
                    },
                    enabled(
                        !self.connection.busy && !self.connection.scanning,
                        if connected { Kind::Flat } else { Kind::Primary },
                    ),
                )
                .h(s.p(26.))
                .when(connected, |b| b.text_color(s.muted))
                .tooltip(tip(self.t(if connected {
                    "disconnectDevice"
                } else {
                    "connectDevice"
                })))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_connection(cx))),
            )
            .child(
                s.button("settings", "settings", "", Kind::Flat)
                    .h(s.p(26.))
                    .when(self.page == Page::Settings, |b| {
                        b.bg(if s.dark { s.surface } else { s.hover })
                            .text_color(s.ink)
                    })
                    .tooltip(tip(self.t("settings")))
                    .on_click(cx.listener(|this, _, w, cx| {
                        let next = if this.page == Page::Settings {
                            this.previous
                        } else {
                            Page::Settings
                        };
                        this.navigate(next, w, cx);
                    })),
            );
        let client_controls = cfg!(target_os = "linux")
            && matches!(window.window_decorations(), Decorations::Client { .. });
        if cfg!(windows) || client_controls {
            let zoomed = window.is_maximized();
            bar = bar.child(s.rule());
            for (kind, icon, key) in [
                (WindowControlArea::Min, "subtract", "windowMinimize"),
                (
                    WindowControlArea::Max,
                    if zoomed {
                        "square-multiple"
                    } else {
                        "maximize"
                    },
                    if zoomed {
                        "windowRestore"
                    } else {
                        "windowMaximize"
                    },
                ),
                (WindowControlArea::Close, "dismiss", "windowClose"),
            ] {
                let close = key == "windowClose";
                bar = bar.child(
                    row()
                        .id(key)
                        .group(key)
                        .flex_none()
                        .justify_center()
                        .h_full()
                        .w(s.p(if mini { 26. } else { 42. }))
                        .window_control_area(kind)
                        .when(client_controls, |b| {
                            b.on_click(cx.listener(move |this, _, w, cx| match kind {
                                WindowControlArea::Min => w.minimize_window(),
                                WindowControlArea::Max => w.zoom_window(),
                                WindowControlArea::Close => this.request_close(cx),
                                WindowControlArea::Drag => {}
                            }))
                        })
                        .when(!cfg!(windows), |b| b.tooltip(tip(self.t(key))))
                        .text_color(s.muted)
                        .hover(move |b| {
                            if close {
                                b.bg(s.danger).text_color(s.on_accent)
                            } else {
                                b.bg(s.hover).text_color(s.ink)
                            }
                        })
                        .active(move |b| {
                            if close {
                                b.bg(s.danger.opacity(0.86)).text_color(s.on_accent)
                            } else {
                                b.bg(s.hover).text_color(s.ink)
                            }
                        })
                        .child(
                            svg()
                                .path(icon)
                                .flex_none()
                                .size(s.p(14.))
                                .group_hover(key, move |b| {
                                    b.text_color(if close { s.on_accent } else { s.ink })
                                }),
                        ),
                );
            }
        }
        bar
    }

    pub(super) fn statusbar(&self, cx: &Context<Self>) -> Div {
        let s = self.skin;
        let limit = crate::recording::point_limit(self.prefs.limit());
        let left = limit.saturating_sub(self.data.len());
        let pct = left * 100 / limit;
        let remaining = left as f64 * self.prefs.rate() as f64 / 1000.;
        let state = if self.recording {
            "recording"
        } else if self.connection.connected() {
            if self.data.is_empty() {
                "connected"
            } else {
                "pause"
            }
        } else {
            "disconnected"
        };
        let color = if self.recording {
            s.rec
        } else if self.connection.connected() {
            s.live
        } else {
            s.muted
        };
        let connected = self.connection.connected();
        let toggle = row()
            .id("status-record")
            .flex_none()
            .h_full()
            .px(s.p(6.))
            .gap(s.p(6.))
            .text_color(color)
            .font_weight(FontWeight::MEDIUM)
            .when(connected && !self.connection.busy, |b| {
                b.cursor_pointer()
                    .hover(move |b| b.bg(s.hover))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_record(cx)))
            })
            .tooltip(tip(self.t(if connected {
                "toggleRecording"
            } else {
                "pleaseConnect"
            })))
            .when(connected, |b| {
                b.child(
                    s.icon(if self.recording { "pause" } else { "play" }, 13.)
                        .text_color(color),
                )
            })
            .when(!connected, |b| b.child(s.dot(color)))
            .child(self.t(state));
        let mut bar = row()
            .h(s.p(24.))
            .flex_none()
            .w_full()
            .gap(s.p(8.))
            .px(s.p(10.))
            .bg(s.chrome)
            .border_t_1()
            .border_color(s.line)
            .text_size(s.p(11.5))
            .whitespace_nowrap()
            .overflow_hidden()
            .child(toggle)
            .child(spacer());
        let remaining = self
            .t("remainingTime")
            .replace("{percent}", &pct.to_string())
            .replace("{duration}", &duration(remaining));
        for (label, text, width) in [
            ("duration", duration(self.data.last_x()), 0.),
            ("sampleRate", frequency(self.prefs.rate()), 660.),
            ("samples", self.data.len().to_string(), 0.),
            ("remaining", remaining, 770.),
        ] {
            if self.size.width > width {
                bar = bar
                    .child(s.label(self.t(label)).text_size(s.p(11.5)))
                    .child(
                        div()
                            .font_family(self.mono())
                            .font_features(tabular_features())
                            .text_color(s.ink)
                            .child(text),
                    );
                if label != "remaining" {
                    bar = bar.child(div().flex_none().w(px(1.)).h(s.p(12.)).bg(s.line));
                }
            }
        }
        bar.child(
            div()
                .w(s.p(56.))
                .h(s.p(5.))
                .rounded(s.p(3.))
                .overflow_hidden()
                .bg(s.bg)
                .border_1()
                .border_color(s.line)
                .child(
                    div()
                        .h_full()
                        .w(relative(pct as f32 / 100.))
                        .rounded(s.p(2.))
                        .bg(if pct <= 10 { s.danger } else { s.ok }),
                ),
        )
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing || self.composing(window, cx) {
            return;
        }
        let key = &event.keystroke;
        if let Some(Panel::Font(field)) = self.panel {
            if matches!(key.key.as_str(), "up" | "down" | "enter") {
                self.font_key(field, &key.key, cx);
                cx.stop_propagation();
                return;
            }
        }
        if key.key == "tab" && !matches!(self.panel, Some(Panel::Shortcut(_))) {
            if key.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            if self.panel.is_some() && !self.dialog_focus.contains_focused(window, cx) {
                self.dialog_focus.focus(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if event.is_held {
            return;
        }
        if key.key == "escape" {
            if self.panel.is_some() {
                self.dismiss(cx);
                if let Some(focus) = self.form.return_focus.take() {
                    self.form.focus = false;
                    focus.focus(window, cx);
                    return;
                }
            } else if self.page == Page::Settings {
                self.navigate(self.previous, window, cx);
            } else {
                self.chart.reset_view();
                self.update_range_stats(cx);
            }
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        if let Some(Panel::Shortcut(id)) = self.panel {
            if let Some(text) = binding(key) {
                self.rebind(id, &text, cx);
            }
            return;
        }
        if let Some(panel) = self.panel {
            if key.key == "enter"
                && (self.dialog_focus.is_focused(window) || self.editing(window, cx))
            {
                self.accept(panel, cx);
            }
            return;
        }
        if self.editing(window, cx) {
            return;
        }
        let Some(binding) = binding(key) else {
            return;
        };
        if matches!(binding.as_str(), "Mod+W" | "Mod+Q") {
            self.request_close(cx);
            return;
        }
        let monitor = self.page == Page::Monitor;
        if !monitor && self.page != Page::Pd {
            return;
        }
        let Some((action, _)) = SHORTCUTS
            .iter()
            .find(|(id, _)| self.prefs.values["shortcuts"][*id] == binding)
        else {
            return;
        };
        match *action {
            "record" if monitor => self.toggle_record(cx),
            "mark" if monitor => self.add_marker(self.chart.cursor, cx),
            "import" => self.pick_import(!monitor, cx),
            "export" => self.export_data(!monitor, false, cx),
            "exportBoth" if monitor => self.export_data(false, true, cx),
            "clear" => self.request_clear(!monitor, cx),
            _ => {}
        }
    }

    pub(super) fn toast(&self, message: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        row()
            .id("toast")
            .absolute()
            .right(s.p(12.))
            .bottom(s.p(32.))
            .max_w(s.p(self.size.width.min(460.) - 28.))
            .bg(s.raised)
            .rounded(s.p(7.))
            .border_1()
            .border_color(s.line_strong)
            .px(s.p(11.))
            .py(s.p(9.))
            .gap(s.p(8.))
            .text_size(s.p(12.5))
            .text_color(s.ink)
            .shadow_md()
            .occlude()
            .child(s.icon("info", 15.).text_color(s.hot))
            .child(div().min_w_0().child(message))
            .child(s.icon("dismiss", 14.))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.notification = None;
                cx.notify();
            }))
    }
}
