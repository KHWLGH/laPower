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

struct Tip(String);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let unit = window.rem_size() / 16.;
        div()
            .text_size(unit * 12.)
            .line_height(relative(1.4))
            .text_color(rgb(0xffffff))
            .px(unit * 9.)
            .py(unit * 6.)
            .max_w((unit * 350.).min(window.viewport_size().width - unit * 24.))
            .bg(rgb(0x1a2440))
            .border_1()
            .border_color(rgb(0x394560))
            .rounded(unit * 6.)
            .shadow_md()
            .child(self.0.clone())
    }
}

pub(super) fn tip(message: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| cx.new(|_| Tip(message.clone())).into()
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
        let status = if connected { s.good } else { s.faint };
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
            (Page::Monitor, "monitor", "heart-pulse"),
            (Page::Pd, "pdAnalysis", "flash"),
            (Page::Protocol, "protocolControl", "options"),
        ];
        let mut bar = row()
            .flex_none()
            .h(s.p(50.))
            .w_full()
            .bg(s.raised)
            .border_b_1()
            .border_color(s.grid)
            .pl(s.p(if cfg!(target_os = "macos") {
                82.
            } else if mini {
                4.
            } else {
                12.
            }))
            .gap(s.p(if mini { 1. } else { 3. }))
            .when(self.size.width >= 1080., |bar| {
                bar.child(
                    row()
                        .gap(s.p(7.))
                        .mr(s.p(12.))
                        .flex_none()
                        .child(img(APP_ICON.clone()).size(s.p(25.)))
                        .child(
                            div()
                                .text_size(s.p(17.))
                                .font_weight(FontWeight::BOLD)
                                .child("laPower"),
                        ),
                )
            });
        for (page, key, icon) in pages {
            let selected = self.page == page;
            bar = bar.child(
                row()
                    .id(key)
                    .flex_none()
                    .gap(s.p(7.))
                    .px(s.p(if compact { 8. } else { 13. }))
                    .h(s.p(33.))
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .rounded(s.p(8.))
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_size(s.p(13.5))
                    .text_color(if selected { s.hot } else { s.muted })
                    .when(selected, |b| b.bg(s.tint))
                    .when(!selected, |b| {
                        b.hover(move |b| b.bg(s.hover).text_color(s.text))
                    })
                    .focus_visible(move |b| b.bg(s.tint).text_color(s.hot))
                    .child(
                        s.icon(icon, 18.)
                            .text_color(if selected { s.hot } else { s.muted }),
                    )
                    .when(!compact || (selected && !mini), |b| b.child(self.t(key)))
                    .tooltip(tip(self.t(key)))
                    .on_click(cx.listener(move |this, _, w, cx| this.navigate(page, w, cx))),
            );
        }
        bar = bar
            .child(
                spacer()
                    .min_w(s.p(if mini { 6. } else { 26. }))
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
                    .max_w(s.p(if compact { 168. } else { 275. }))
                    .gap(s.p(8.))
                    .px(s.p(11.))
                    .h(s.p(32.))
                    .rounded(s.p(7.))
                    .bg(s.panel)
                    .border_1()
                    .border_color(if expanded { s.hot } else { s.line })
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
                            .hover(move |b| b.bg(s.hover).border_color(s.faint))
                            .on_popup(cx, Self::device_menu)
                    })
                    .child(s.dot(status))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(if connected { s.text } else { s.muted })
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
                .tooltip(tip(self.t("refreshDevices")))
                .on_click(cx.listener(|this, _, _, cx| this.refresh_devices(cx))),
            )
            .child(
                s.button("device-info", "info", "", Kind::Flat)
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
                        if connected {
                            Kind::Plain
                        } else {
                            Kind::Primary
                        },
                    ),
                )
                .tooltip(tip(self.t(if connected {
                    "disconnectDevice"
                } else {
                    "connectDevice"
                })))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_connection(cx))),
            )
            .child(
                s.button(
                    "settings",
                    "settings",
                    "",
                    active(self.page == Page::Settings),
                )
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
                        .tooltip(tip(self.t(key)))
                        .hover(move |b| {
                            if close {
                                b.bg(s.danger).text_color(white())
                            } else {
                                b.bg(s.hover)
                            }
                        })
                        .child(s.icon(icon, 16.)),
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
            s.danger
        } else if self.connection.connected() {
            s.good
        } else {
            s.muted
        };
        let connected = self.connection.connected();
        let toggle = row()
            .id("status-record")
            .flex_none()
            .h_full()
            .px(s.p(5.))
            .gap(s.p(7.))
            .text_color(color)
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
                    s.icon(if self.recording { "pause" } else { "play" }, 15.)
                        .text_color(color),
                )
            })
            .when(!connected, |b| b.child(s.dot(color)))
            .child(self.t(state));
        let mut bar = row()
            .h(s.p(32.))
            .flex_none()
            .w_full()
            .gap(s.p(10.))
            .px(s.p(14.))
            .bg(s.raised)
            .border_t_1()
            .border_color(s.line)
            .text_size(s.p(12.))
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
                    .child(s.label(self.t(label)))
                    .child(div().font_family(self.mono()).child(text));
                if label != "remaining" {
                    bar = bar.child(s.rule());
                }
            }
        }
        bar.child(
            div()
                .w(s.p(61.))
                .h(s.p(4.))
                .rounded(s.p(1.))
                .bg(s.line)
                .child(
                    div()
                        .h_full()
                        .w(relative(pct as f32 / 100.))
                        .bg(if pct <= 10 { s.danger } else { s.good }),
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
            .right(s.p(14.))
            .bottom(s.p(39.))
            .max_w(s.p(self.size.width.min(490.) - 32.))
            .bg(s.raised)
            .rounded(s.p(10.))
            .border_1()
            .border_color(s.line)
            .border_l_2()
            .pl(s.p(14.))
            .pr(s.p(10.))
            .py(s.p(12.))
            .gap(s.p(9.))
            .shadow_md()
            .occlude()
            .child(s.icon("info", 18.).text_color(s.hot))
            .child(div().min_w_0().child(message))
            .child(s.icon("dismiss", 15.))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.notification = None;
                cx.notify();
            }))
    }
}
