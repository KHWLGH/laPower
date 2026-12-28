// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! The native window owns presentation only. Device and file work runs off the
//! window thread, including final receipt validation on close.
#[cfg(feature = "bench-window")]
#[path = "../../../bench/gpui-window.rs"]
pub mod bench_window;
mod chart;
mod connection;
mod dialog;
mod files;
mod input;
mod menu;
mod monitor;
mod pd;
mod preferences;
mod protocol;
mod reports;
mod scroll;
mod settings;
mod shell;
#[cfg(feature = "showcase")]
#[path = "../../../tools/showcase/capture.rs"]
pub mod showcase;
mod theme;

use crate::events::{Feed, Notice};
use crate::recording::{Recording, Values};
use crate::AppState;
use dialog::Panel;
use gpui::{prelude::*, *};
use menu::{Dropdown, PopupTrigger};
use preferences::Preferences;
use scroll::ScrollIntoView;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::*;

actions!(lapower, [OpenSettings, QuitApplication]);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Monitor,
    Pd,
    Protocol,
    Settings,
}

impl Page {
    fn from_saved(view: &str) -> Self {
        match view {
            "pd" => Self::Pd,
            "trigger" => Self::Protocol,
            "settings" => Self::Settings,
            _ => Self::Monitor,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Monitor => "monitor",
            Self::Pd => "pd",
            Self::Protocol => "trigger",
            Self::Settings => "settings",
        }
    }
}

struct Desktop {
    backend: Arc<AppState>,
    feed: Arc<Feed>,
    connection: connection::Connection,
    data: Recording,
    live: Option<Values>,
    recording: bool,
    visible: bool,
    hidden_update: bool,
    last_refresh: Option<Instant>,
    refresh_pending: bool,
    chart: chart::Chart,
    pd: pd::Analysis,
    protocol: protocol::Protocol,
    files: files::Files,
    reports: reports::Reports,
    settings: settings::Settings,
    prefs: Preferences,
    saved: Arc<preferences::Saved>,
    save_id: u64,
    skin: Skin,
    skin_key: Option<SkinKey>,
    sidebar_view: Entity<monitor::SidebarView>,
    default_mono: SharedString,
    size: Size<f32>,
    focus: FocusHandle,
    dialog_focus: FocusHandle,
    page: Page,
    previous: Page,
    panel: Option<Panel>,
    menu: Option<Dropdown>,
    scroll_drag: Option<scroll::ScrollDrag>,
    form: dialog::Form,
    fields: input::Fields,
    notification: Option<String>,
    notification_id: u64,
    closing: bool,
}

impl Desktop {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut result = Self::create(window, cx);
        Self::observe_quit(cx);
        result.refresh_devices(cx);
        result.init_files(cx);
        result.load_background(cx);
        if result.page == Page::Settings {
            result.load_fonts(cx);
        }
        crate::boot_timing::mark("uiReady");
        window.on_next_frame(|_, _| crate::boot_timing::mark("nativeFrameReady"));
        result
    }

    fn create(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (sender, receiver) = async_channel::unbounded();
        let feed = Arc::new(Feed::new(sender));
        let backend = Arc::new(AppState::default());
        let settings = Preferences::load();
        let load_error = settings.as_ref().err().map(ToString::to_string);
        let prefs = settings.unwrap_or_default();
        if cfg!(target_os = "macos") {
            cx.bind_keys([
                KeyBinding::new("cmd-,", OpenSettings, None),
                KeyBinding::new("cmd-q", QuitApplication, None),
            ]);
            prefs.install_menu(cx);
        }
        backend.sample_rate.store(prefs.rate(), Ordering::Release);
        backend
            .pd_capture_enabled
            .store(!prefs.flag("pdFollowRecording"), Ordering::Release);
        feed.capture.lock().unwrap().set_limits(prefs.limits(false));

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = view.update(cx, |this, cx| this.request_close(cx));
            false
        });
        cx.observe_window_appearance(window, |_, _, cx| cx.notify())
            .detach();
        cx.observe_window_bounds(window, |this, _, cx| this.close_popups(cx))
            .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.close_popups(cx);
            }
        })
        .detach();
        cx.observe_window_visibility(window, |this, _, window, cx| {
            this.visible = window.is_visible();
            if this.visible && (this.hidden_update || this.feed.dirty.load(Ordering::Acquire)) {
                this.refresh_snapshot(cx);
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            while let Ok(first) = receiver.recv().await {
                let mut batch = vec![first];
                while let Ok(next) = receiver.try_recv() {
                    if matches!(next, Notice::Refresh)
                        && matches!(batch.last(), Some(Notice::Refresh))
                    {
                        continue;
                    }
                    batch.push(next);
                }
                if this
                    .update(cx, |this, cx| {
                        for notice in batch {
                            this.receive(notice, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let sidebar_view = cx.new(|_| monitor::SidebarView::default());
        let mut result = Self {
            backend,
            feed,
            focus,
            dialog_focus: cx.focus_handle(),
            connection: Default::default(),
            data: Recording::default(),
            live: None,
            recording: false,
            visible: window.is_visible(),
            hidden_update: false,
            last_refresh: None,
            refresh_pending: false,
            chart: Default::default(),
            pd: Default::default(),
            protocol: protocol::Protocol::new(),
            files: Default::default(),
            reports: Default::default(),
            settings: Default::default(),
            saved: Default::default(),
            save_id: 0,
            skin: Skin::new(&prefs, window),
            skin_key: Skin::cache_key(&prefs, window, false),
            sidebar_view,
            default_mono: default_mono(window),
            size: size(1280., 800.),
            page: Page::from_saved(prefs.text("activeView")),
            previous: Page::Monitor,
            prefs,
            panel: None,
            menu: None,
            scroll_drag: None,
            form: Default::default(),
            fields: Default::default(),
            notification: None,
            notification_id: 0,
            closing: false,
        };
        if let Some(detail) = load_error {
            result.alert(
                result.t("settingsLoadFailed").replace("{detail}", &detail),
                cx,
            );
        }
        result
    }

    fn work<R: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> R + Send + 'static,
        finish: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        let task = cx.background_spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                finish(this, result, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Background work that does not trigger a full-window repaint unless `finish` explicitly notifies.
    fn work_quiet<R: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> R + Send + 'static,
        finish: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
    ) {
        let task = cx.background_spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                finish(this, result, cx);
            });
        })
        .detach();
    }

    fn copy_text(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.notify_for(self.t("copied"), Duration::from_secs(2), cx);
    }

    fn alert(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.notify_for(message.into(), Duration::from_secs(8), cx);
    }

    fn notify_for(&mut self, message: String, duration: Duration, cx: &mut Context<Self>) {
        self.notification = Some(message);
        self.notification_id += 1;
        let id = self.notification_id;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                if this.notification_id == id {
                    this.notification = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_gesture(cx);
        self.finish_slider(cx);
        self.pd.resize_start = None;
        if self.scroll_drag.take().is_some() {
            cx.notify();
        }
        if self.page != Page::Settings {
            self.previous = self.page;
        }
        self.page = page;
        self.dismiss(cx);
        self.chart.cursor = None;
        self.focus.focus(window, cx);
        self.set("activeView", page.key(), cx);
        if page == Page::Settings {
            self.load_fonts(cx);
        }
        if page == Page::Monitor {
            self.refresh_snapshot(cx);
        }
    }

    // Throttle only snapshots. The consumer commits and acknowledges every
    // sample, and boundary, pause and end notices bypass this timer.
    fn queue_refresh(&mut self, cx: &mut Context<Self>) {
        if self.refresh_pending || !self.feed.dirty.load(Ordering::Acquire) {
            return;
        }
        let interval = Duration::from_millis(if !self.visible {
            250
        } else if self.page == Page::Monitor && !self.chart.is_dragging() {
            16
        } else {
            80
        });
        let delay = self.last_refresh.map_or(Duration::ZERO, |last| {
            interval.saturating_sub(last.elapsed())
        });
        if delay.is_zero() {
            self.sync_snapshot(false, cx);
            return;
        }
        self.refresh_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                this.refresh_pending = false;
                if this.feed.dirty.load(Ordering::Acquire) {
                    this.sync_snapshot(false, cx);
                }
            });
        })
        .detach();
    }

    fn refresh_snapshot(&mut self, cx: &mut Context<Self>) {
        self.sync_snapshot(true, cx);
    }

    fn sync_snapshot(&mut self, force_notify: bool, cx: &mut Context<Self>) {
        self.last_refresh = Some(Instant::now());
        self.feed.dirty.store(false, Ordering::Release);
        let (data, mut live, external, recording) = {
            let state = self.feed.capture.lock().unwrap();
            (
                state.data.clone(),
                state.live,
                state.external,
                state.recording(),
            )
        };
        if self.connection.temp_on && self.prefs.text("tempSource") == "external" {
            live.get_or_insert([f64::NAN; 8])[3] = external.unwrap_or(f64::NAN);
        }
        let data_same = self.data.len() == data.len()
            && self.data.last_x().to_bits() == data.last_x().to_bits()
            && self.data.summary.energy.wh.to_bits() == data.summary.energy.wh.to_bits()
            && Arc::ptr_eq(&self.data.markers, &data.markers)
            && self.data.source.devices == data.source.devices;
        let live_same = match (self.live, live) {
            (None, None) => true,
            (Some(a), Some(b)) => a
                .iter()
                .zip(b.iter())
                .all(|(x, y)| x.to_bits() == y.to_bits()),
            _ => false,
        };
        let state_same = data_same && live_same && self.recording == recording;
        if !data_same {
            self.data = data;
        }
        self.live = live;
        self.recording = recording;
        if !data_same || force_notify {
            self.chart.follow(&self.data, self.recording);
            if self.visible && self.page == Page::Monitor {
                self.update_range_stats(cx);
            }
            self.spool(false, cx);
        }
        if !self.visible && !force_notify {
            if !state_same {
                self.hidden_update = true;
            }
            return;
        }
        self.hidden_update = false;
        if force_notify || !state_same {
            cx.notify();
        }
    }

    fn receive(&mut self, notice: Notice, cx: &mut Context<Self>) {
        match notice {
            Notice::Refresh => self.queue_refresh(cx),
            Notice::NearLimit {
                generation,
                segment,
                used,
                limit,
            } => {
                if self.connection.generation == Some(generation)
                    && self.feed.capture.lock().unwrap().active_segment() == Some(segment)
                {
                    self.alert(
                        self.t("limitWarning")
                            .replace("{used}", &used.to_string())
                            .replace("{limit}", &limit.to_string()),
                        cx,
                    );
                }
            }
            Notice::Pause {
                generation,
                segment,
                reason,
            } => {
                if self.connection.generation == Some(generation)
                    && self.feed.capture.lock().unwrap().active_segment() == Some(segment)
                {
                    self.connection.pause_requested = true;
                    let message = if reason == "recordLimit" {
                        self.t("limitReached")
                            .replace("{limit}", &format!("{} MB", self.prefs.limit()))
                    } else {
                        self.t(reason)
                    };
                    self.alert(message, cx);
                    self.run_pending(cx);
                }
            }
            Notice::End(end) => self.stream_ended(end, cx),
            Notice::Pd {
                generation,
                through,
            } => self.catch_up(generation, Some(through), cx),
            Notice::Divider { generation, time } => self.pd_divider(generation, time, cx),
            Notice::TemperatureLost => self.temperature_lost(cx),
            Notice::StreamError { generation, error } => self.stream_error(generation, error, cx),
            Notice::HighRateFailed { generation, error } => {
                if self.connection.generation == Some(generation) {
                    self.set("sampleRate", 10, cx);
                    self.alert(self.t("highRateFallback").replace("{detail}", &error), cx);
                }
            }
            Notice::PdmClosed { generation } => self.pdm_closed(generation, cx),
            Notice::TriggerProgress {
                generation,
                request,
                update,
            } => self.trigger_progress(generation, &request, update, cx),
        }
    }
}

impl Render for Desktop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.panel.is_none() && std::mem::take(&mut self.form.focus) {
            let focus = self
                .form
                .return_focus
                .take()
                .unwrap_or_else(|| self.focus.clone());
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        let wallpaper = self.settings.background.is_some();
        let next_skin_key = Skin::cache_key(&self.prefs, window, wallpaper);
        let s = if next_skin_key.is_some() && next_skin_key == self.skin_key {
            self.skin
        } else {
            let mut s = Skin::new(&self.prefs, window);
            if wallpaper {
                s = s.with_wallpaper();
            }
            self.skin = s;
            self.skin_key = next_skin_key;
            s
        };
        shell::sync_tip_theme(s, cx);
        let viewport = window.viewport_size();
        self.size = size(
            f32::from(viewport.width) / s.scale,
            f32::from(viewport.height) / s.scale,
        );
        let rem = s.p(16.);
        if window.rem_size() != rem {
            window.set_rem_size(rem);
        }
        let content = match self.page {
            Page::Monitor => self.monitor(window.scale_factor(), cx).into_any_element(),
            Page::Pd => self.pd_view(cx).into_any_element(),
            Page::Protocol => self.protocol_view(cx).into_any_element(),
            Page::Settings => self.settings_view(cx).into_any_element(),
        };
        col()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(s.bg)
            .text_color(s.text)
            .font_family(self.ui_font())
            .text_size(s.p(13.))
            .line_height(relative(1.32))
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                if !this.closing && this.panel.is_none() && this.menu.is_none() {
                    this.navigate(Page::Settings, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &QuitApplication, _, cx| this.request_close(cx)))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.menu.is_some() {
                    let key = event.keystroke.key.as_str();
                    this.menu_key(key, cx);
                    if key != "tab" {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }
            }))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_move(cx.listener(Self::pointer_moved))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::pointer_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::pointer_up))
            .children(self.background())
            .child(self.titlebar(window, cx))
            .child(content)
            .child(self.statusbar(cx))
            .when_some(self.panel, |root, panel| {
                root.child(self.dialog(panel, window, cx))
            })
            .when_some(self.menu.as_ref(), |root, menu| {
                root.child(menu.render(self, cx))
            })
            .when_some(self.notification.clone(), |root, notice| {
                root.child(self.toast(notice, cx))
            })
            .when(self.scroll_drag.is_some(), |root| {
                root.child(self.scroll_overlay(cx))
            })
            .when(self.closing, |root| {
                root.child(
                    div()
                        .absolute()
                        .size_full()
                        .bg(black().opacity(0.12))
                        .occlude(),
                )
            })
    }
}

pub fn run() {
    crate::boot_timing::mark("run_enter");
    gpui_platform::application().with_assets(Icons).run(|cx| {
        crate::boot_timing::mark("platformReady");
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.), px(600.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("laPower".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.), px(14.))),
                }),
                app_id: Some("io.github.khwlgh.lapower".into()),
                ..Default::default()
            },
            |window, cx| {
                crate::boot_timing::mark("setup_enter");
                let view = cx.new(|cx| Desktop::new(window, cx));
                crate::boot_timing::mark("setup_exit");
                view
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
