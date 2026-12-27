// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
mod background;
mod slider;

use super::*;
use crate::fonts::{self, SystemFontInfo};
use crate::updates::{self, ProjectPage, UpdateStatus};
use shell::SHORTCUTS;
use std::sync::LazyLock;

const SECTION_ICONS: [&str; 5] = ["settings", "wave", "options", "arrow-clockwise", "info"];

const SECTIONS: [&str; 5] = [
    "appearanceAndLanguage",
    "chartAndRecording",
    "shortcuts",
    "recoveryAndReset",
    "about",
];

#[derive(Default)]
pub(super) struct Settings {
    scroll: ScrollHandle,
    slider: Option<slider::Slider>,
    active: usize,
    fonts: Vec<SystemFontInfo>,
    font_matches: Vec<Option<usize>>,
    font_cursor: usize,
    font_scroll: UniformListScrollHandle,
    component_scroll: UniformListScrollHandle,
    document: std::collections::BTreeMap<usize, usize>,
    license_scroll: std::collections::BTreeMap<(usize, usize), ScrollHandle>,
    loading_fonts: bool,
    checking: bool,
    update: Option<updates::UpdateCheck>,
    pub background: Option<Arc<RenderImage>>,
    background_busy: bool,
    image_id: u64,
}

static LEGAL: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/legal-notices.json")).unwrap()
});

impl Desktop {
    fn section(&self, index: usize, card: Div) -> Div {
        let s = self.skin;
        col()
            .flex_none()
            .w_full()
            .max_w(s.p(720.))
            .mx_auto()
            .min_w_0()
            .mb(s.p(22.))
            .gap(s.p(7.))
            .child(
                div()
                    .px(s.p(4.))
                    .text_size(s.p(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(s.muted)
                    .child(self.t(SECTIONS[index])),
            )
            .child(card)
    }

    fn group(&self, items: impl IntoIterator<Item = AnyElement>) -> Div {
        let s = self.skin;
        let mut card = s.card().flex_none();
        let mut first = true;
        for item in items {
            if !first {
                card = card.child(s.inset_divider());
            }
            first = false;
            card = card.child(item);
        }
        card
    }

    pub(super) fn setting(&self, label: &str, hint: &str, control: impl IntoElement) -> Div {
        let s = self.skin;
        row()
            .reveal_on_tab(&self.settings.scroll)
            .justify_between()
            .gap(s.p(if self.size.width < 620. { 8. } else { 16. }))
            .px(s.p(14.))
            .py(s.p(11.))
            .flex_none()
            .flex_wrap()
            .child(
                col()
                    .flex_1()
                    .min_w(s.p(160.))
                    .gap(s.p(2.))
                    .child(
                        div()
                            .text_size(s.p(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(s.ink)
                            .child(self.t(label)),
                    )
                    .when(!hint.is_empty(), |b| {
                        b.child(s.label(self.t(hint)).text_size(s.p(11.5)))
                    }),
            )
            .child(row().flex_none().justify_end().child(control))
    }

    fn switches(
        &self,
        key: &'static str,
        options: &[(&'static str, &str)],
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        s.segments().children(options.iter().map(|&(value, label)| {
            let selected = self.prefs.text(key) == value;
            s.seg(value, self.t(label), selected)
                .on_click(cx.listener(move |this, _, _, cx| this.set(key, value, cx)))
        }))
    }

    fn language_selector(&self, cx: &Context<Self>) -> Stateful<Div> {
        const LANGUAGES: [&str; 5] = ["auto", "zh-CN", "zh-TW", "en", "ja"];
        let selected = LANGUAGES
            .iter()
            .position(|&lang| lang == self.prefs.text("language"))
            .unwrap_or_default();
        let mut items = [
            "followSystem",
            "simplifiedChinese",
            "traditionalChinese",
            "english",
            "japanese",
        ]
        .map(|key| self.t(key));
        let system = LANGUAGES
            .iter()
            .position(|&lang| lang == *preferences::SYSTEM_LANGUAGE)
            .unwrap_or(3);
        items[0] = format!("{} ({})", items[0], items[system]);
        self.select_button("language", items[selected].clone(), true)
            .w(self
                .skin
                .p(if self.size.width < 620. { 216. } else { 256. }))
            .on_popup(cx, move |this, anchor, cx| {
                this.show_menu(
                    "language",
                    anchor,
                    items.clone(),
                    Some(selected),
                    cx,
                    |this, i, cx| {
                        this.set("language", LANGUAGES[i], cx);
                    },
                );
            })
    }

    fn stepper(&self, key: &'static str, unit: &'static str, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let value = self.slider_value(key);
        let (min, max, step) = numeric_bounds(key);
        let adjust = |icon: &'static str, direction: f64| {
            let next = (value + step * direction).clamp(min, max);
            s.button(
                (SharedString::from(key), usize::from(direction > 0.)),
                icon,
                "",
                enabled(next != value, Kind::Flat),
            )
            .w(s.p(28.))
            .h(s.p(28.))
            .px_0()
            .when(next != value, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_number(key, next, cx);
                }))
            })
        };
        let show_slider = matches!(
            key,
            "backgroundOpacity" | "backgroundBlur" | "uiScalePercent"
        );
        let number = s
            .button(key, "", "", Kind::Plain)
            .h(s.p(26.))
            .min_w(s.p(if show_slider { 66. } else { 82. }))
            .px(s.p(8.))
            .child(
                row()
                    .items_end()
                    .gap(s.p(3.))
                    .child(self.num(format!("{value}")).text_color(s.ink))
                    .child(
                        div()
                            .text_size(s.p(11.))
                            .text_color(s.muted)
                            .pb(s.p(0.5))
                            .child(unit),
                    ),
            )
            .flyout(Panel::Number(key), cx);
        let controls = row().gap(s.p(3.)).child(adjust("subtract", -1.));
        if show_slider {
            controls
                .child(self.slider(key, cx))
                .child(adjust("add", 1.))
                .child(div().pl(s.p(4.)).child(number))
        } else {
            controls.child(number).child(adjust("add", 1.))
        }
    }

    pub(super) fn apply_number(&mut self, key: &str, n: f64, cx: &mut Context<Self>) {
        self.set(key, n.round() as u64, cx);
        if key == "backgroundBlur" {
            self.load_background(cx);
        }
        if key == "recordLimitMb" && self.recording && self.feed.capture.lock().unwrap().full() {
            self.connection.pause_requested = true;
            self.run_pending(cx);
        }
    }

    fn font_preview(&self) -> Div {
        let s = self.skin;
        let stacked = self.size.width < 640.;
        let samples = [
            ("12.345", ["11.98", "12.21", "12.41"], 0.85_f32, 0.53_f32),
            ("2.500", ["0.42", "1.96", "2.68"], 0.92_f32, 0.68_f32),
            ("30.86", ["5.03", "23.93", "33.12"], 0.92_f32, 0.67_f32),
        ];
        let stat_keys = ["minimum", "average", "maximum"];
        let mut columns = div().flex().w_full().when(stacked, |b| b.flex_col());
        for (i, (value, stats, level, avg_mark)) in samples.into_iter().enumerate() {
            if i > 0 {
                columns = columns.child(if stacked {
                    div().flex_none().h(px(1.)).w_full().my(s.p(9.)).bg(s.grid)
                } else {
                    div()
                        .flex_none()
                        .w(px(1.))
                        .mx(s.p(14.))
                        .my(s.p(2.))
                        .bg(s.grid)
                });
            }
            let accent = s.colors[i];
            let mut inline_stats = row().flex_wrap().gap_x(s.p(8.)).gap_y(s.p(2.));
            for (n, stat_value) in stats.into_iter().enumerate() {
                inline_stats = inline_stats.child(
                    row()
                        .gap(s.p(3.))
                        .child(
                            div()
                                .text_size(s.p(10.))
                                .text_color(s.faint)
                                .child(self.t(stat_keys[n])),
                        )
                        .child(
                            self.num(stat_value)
                                .text_size(s.p(10.5))
                                .text_color(s.muted),
                        ),
                );
            }
            let meter = div()
                .relative()
                .w_full()
                .h(s.p(3.))
                .rounded_full()
                .bg(if s.dark { s.surface } else { s.hover })
                .child(
                    div()
                        .h_full()
                        .w(relative(level))
                        .rounded_full()
                        .bg(accent.opacity(0.85)),
                )
                .child(
                    div()
                        .absolute()
                        .left(relative(avg_mark))
                        .top(-s.p(1.))
                        .w(px(1.5))
                        .h(s.p(5.))
                        .rounded_full()
                        .bg(s.ink.opacity(0.45)),
                );
            columns = columns.child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(s.p(5.))
                    .child(
                        row().gap(s.p(6.)).child(s.dot(accent)).child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(s.p(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(s.muted)
                                .child(self.t(LABELS[i])),
                        ),
                    )
                    .child(
                        row()
                            .items_end()
                            .gap(s.p(4.))
                            .child(
                                self.num(value)
                                    .text_size(s.p(20.))
                                    .line_height(s.p(22.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(s.ink),
                            )
                            .child(
                                div()
                                    .text_size(s.p(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(accent)
                                    .pb(s.p(1.5))
                                    .child(UNITS[i]),
                            ),
                    )
                    .child(meter)
                    .child(inline_stats),
            );
        }
        div().flex_none().px(s.p(14.)).py(s.p(12.)).child(
            col()
                .w_full()
                .gap(s.p(10.))
                .px(s.p(14.))
                .py(s.p(12.))
                .rounded(s.p(6.))
                .bg(s.plot_bg)
                .border_1()
                .border_color(s.line)
                .child(columns)
                .child(
                    row()
                        .flex_wrap()
                        .gap(s.p(6.))
                        .pt(s.p(8.))
                        .border_t_1()
                        .border_color(s.grid)
                        .child(
                            row()
                                .gap(s.p(6.))
                                .child(
                                    div()
                                        .text_size(s.p(11.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(s.ink)
                                        .child("laPower"),
                                )
                                .child(div().text_size(s.p(11.5)).text_color(s.faint).child("·"))
                                .child(s.label(self.t("fontPreviewUi")).text_size(s.p(11.5))),
                        )
                        .child(spacer())
                        .child(
                            s.label(self.t("fontPreviewCaption"))
                                .text_size(s.p(11.5))
                                .text_color(s.faint),
                        ),
                ),
        )
    }

    fn appearance_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut items = vec![
            self.setting(
                "theme",
                "followSystemAppearance",
                self.switches(
                    "theme",
                    &[
                        ("system", "followSystem"),
                        ("light", "light"),
                        ("dark", "dark"),
                    ],
                    cx,
                ),
            )
            .into_any_element(),
            self.setting("language", "languageHint", self.language_selector(cx))
                .into_any_element(),
        ];
        for (key, label) in match self.prefs.locale {
            "ja" => [("jaFont", "cjkFont"), ("latinFont", "latinFont")],
            "en" => [("enUiFont", "cjkFont"), ("enMonoFont", "latinFont")],
            _ => [("cjkFont", "cjkFont"), ("latinFont", "latinFont")],
        } {
            let family = self.prefs.text(key);
            let text = if family.is_empty() {
                let default = if matches!(key, "enMonoFont" | "latinFont") {
                    self.mono()
                } else {
                    self.ui_font()
                };
                if default.starts_with('.') {
                    self.t("fontDefault")
                } else {
                    self.t("fontDefaultNamed").replace("{name}", &default)
                }
            } else {
                family.to_owned()
            };
            items.push(
                self.setting(
                    label,
                    &format!("{label}Hint"),
                    row()
                        .gap(s.p(6.))
                        .child(
                            self.select_button(key, text.clone(), true)
                                .w(s.p(if self.size.width < 620. { 182. } else { 222. }))
                                .tooltip(shell::tip(text))
                                .on_popup(cx, move |this, bounds, cx| {
                                    this.load_fonts(cx);
                                    this.open_at(Panel::Font(key), bounds, cx);
                                }),
                        )
                        .child(
                            s.button(
                                format!("reset-{key}"),
                                "arrow-clockwise",
                                "",
                                enabled(!family.is_empty(), Kind::Flat),
                            )
                            .tooltip(shell::tip(self.t("fontReset")))
                            .when(!family.is_empty(), |b| {
                                b.on_click(cx.listener(move |this, _, _, cx| this.set(key, "", cx)))
                            }),
                        ),
                )
                .into_any_element(),
            );
        }
        items.extend([
            self.font_preview().into_any_element(),
            self.setting(
                "customBackground",
                "customBackgroundHint",
                row()
                    .gap(s.p(6.))
                    .flex_wrap()
                    .when_some(self.settings.background.clone(), |row, image| {
                        row.child(
                            div()
                                .flex_none()
                                .w(s.p(50.))
                                .h(s.p(28.))
                                .rounded(s.p(5.))
                                .overflow_hidden()
                                .border_1()
                                .border_color(s.line_strong)
                                .child(img(image).size_full().object_fit(ObjectFit::Cover)),
                        )
                    })
                    .child(
                        s.button(
                            "choose-bg",
                            "",
                            self.t("chooseBackground"),
                            enabled(!self.settings.background_busy, Kind::Plain),
                        )
                        .when(!self.settings.background_busy, |b| {
                            b.on_click(cx.listener(|this, _, _, cx| this.choose_background(cx)))
                        }),
                    )
                    .when(self.settings.background.is_some(), |row| {
                        row.child(
                            s.button("clear-bg", "", self.t("restoreBackground"), Kind::Flat)
                                .on_click(cx.listener(|this, _, _, cx| this.clear_background(cx))),
                        )
                    }),
            )
            .into_any_element(),
            self.setting(
                "backgroundOpacity",
                "backgroundOpacityHint",
                self.stepper("backgroundOpacity", "%", cx),
            )
            .into_any_element(),
            self.setting(
                "backgroundBlur",
                "backgroundBlurHint",
                self.stepper("backgroundBlur", "px", cx),
            )
            .into_any_element(),
            self.setting(
                "uiScale",
                "uiScaleHint",
                self.stepper("uiScalePercent", "%", cx),
            )
            .into_any_element(),
        ]);
        self.section(0, self.group(items))
    }

    fn recording_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut items = vec![self
            .setting(
                "headroom",
                "headroomHint",
                row()
                    .gap(s.p(7.))
                    .flex_wrap()
                    .child(self.switches(
                        "chartHeadroomMode",
                        &[("auto", "automatic"), ("custom", "custom")],
                        cx,
                    ))
                    .when(self.prefs.text("chartHeadroomMode") == "custom", |b| {
                        b.child(self.stepper("chartHeadroomPercent", "%", cx))
                    }),
            )
            .into_any_element()];
        for (key, hint) in [
            ("chartAutoLineWidth", ""),
            ("signedCurrent", "signedCurrentHint"),
            ("immediateMarker", "immediateMarkerHint"),
            ("useSystemTime", "useSystemTimeHint"),
        ] {
            items.push(
                self.setting(key, hint, self.flag(key, "", cx))
                    .into_any_element(),
            );
        }
        let points = crate::recording::point_limit(self.prefs.limit());
        let expected = shell::duration(points as f64 * self.prefs.rate() as f64 / 1000.);
        items.push(
            self.setting(
                "recordLimit",
                "recordLimitTitle",
                self.stepper("recordLimitMb", "MB", cx),
            )
            .into_any_element(),
        );
        self.section(1, self.group(items)).child(
            row()
                .flex_wrap()
                .gap(s.p(6.))
                .px(s.p(4.))
                .text_size(s.p(11.5))
                .child(
                    div()
                        .font_features(tabular_features())
                        .text_color(s.muted)
                        .child(self.t("points").replace("{count}", &points.to_string())),
                )
                .child(div().text_color(s.faint).child("·"))
                .child(
                    self.num(shell::frequency(self.prefs.rate()))
                        .text_color(s.muted),
                )
                .child(div().text_color(s.faint).child("·"))
                .child(self.num(expected).text_color(s.muted)),
        )
    }

    pub(super) fn rebind(&mut self, id: &str, binding: &str, cx: &mut Context<Self>) {
        if matches!(
            binding,
            "Mod+W" | "Mod+Q" | "Mod+Shift+W" | "Mod+Shift+Q" | "Alt+F4"
        ) {
            self.alert(self.t("shortcutInvalid"), cx);
            return;
        }
        if !binding.is_empty() {
            for (other, label) in SHORTCUTS {
                if other != id && self.prefs.values["shortcuts"][other] == binding {
                    self.alert(
                        self.t("shortcutConflict")
                            .replace("{action}", &self.t(label)),
                        cx,
                    );
                    return;
                }
            }
        }
        self.prefs.values["shortcuts"][id] = binding.into();
        self.save(cx);
        self.dismiss(cx);
    }

    fn shortcut_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let defaults = &preferences::DEFAULTS["shortcuts"];
        let mut items = Vec::with_capacity(SHORTCUTS.len() + 1);
        for (id, label) in SHORTCUTS {
            let binding = self.prefs.values["shortcuts"][id]
                .as_str()
                .unwrap_or_default();
            let default = defaults[id].as_str().unwrap_or_default();
            let bound = !binding.is_empty();
            let text = if !bound {
                self.t("shortcutUnbound")
            } else {
                binding.replace(
                    "Mod",
                    if cfg!(target_os = "macos") {
                        "⌘"
                    } else {
                        "Ctrl"
                    },
                )
            };
            items.push(
                self.setting(
                    label,
                    "",
                    row()
                        .gap(s.p(6.))
                        .child(
                            s.button(id, "", text, Kind::Plain)
                                .min_w(s.p(122.))
                                .when(bound, |b| {
                                    b.font_family(self.mono()).font_features(tabular_features())
                                })
                                .when(!bound, |b| b.text_color(s.muted))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open(Panel::Shortcut(id), cx)
                                })),
                        )
                        .child(
                            s.button(
                                format!("reset-{id}"),
                                "arrow-clockwise",
                                "",
                                enabled(binding != default, Kind::Flat),
                            )
                            .tooltip(shell::tip(self.t("shortcutRestore")))
                            .when(binding != default, |b| {
                                b.on_click(
                                    cx.listener(move |this, _, _, cx| this.rebind(id, default, cx)),
                                )
                            }),
                        ),
                )
                .into_any_element(),
            );
        }
        let modified = &self.prefs.values["shortcuts"] != defaults;
        items.push(
            row()
                .reveal_on_tab(&self.settings.scroll)
                .justify_end()
                .px(s.p(14.))
                .py(s.p(9.))
                .child(
                    s.button(
                        "reset-keys",
                        "arrow-clockwise",
                        self.t("shortcutRestoreAll"),
                        enabled(modified, Kind::Flat),
                    )
                    .when(modified, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.set("shortcuts", defaults.clone(), cx);
                        }))
                    }),
                )
                .into_any_element(),
        );
        self.section(2, self.group(items)).child(
            s.label(self.t("shortcutHelp"))
                .text_size(s.p(11.5))
                .px(s.p(4.)),
        )
    }

    fn recovery_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let count = self.files.recovery_count();
        let mut items = vec![self
            .setting(
                "keepRecovery",
                "keepRecoveryHint",
                s.toggle("keep", "", self.prefs.flag("recordingTempSpool"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let on = !this.prefs.flag("recordingTempSpool");
                        this.set("recordingTempSpool", on, cx);
                        if on && this.recording {
                            this.start_spool();
                            this.refresh_snapshot(cx);
                            this.spool(true, cx);
                        }
                        if !on {
                            this.discard_spool(cx);
                        }
                    })),
            )
            .into_any_element()];
        if count > 0 {
            items.push(
                row()
                    .reveal_on_tab(&self.settings.scroll)
                    .gap(s.p(8.))
                    .px(s.p(14.))
                    .py(s.p(10.))
                    .child(s.dot(s.warn))
                    .child(
                        s.button(
                            "recover",
                            "arrow-clockwise",
                            self.t("recoveryFound")
                                .replace("{count}", &count.to_string()),
                            Kind::Plain,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Recovery, cx))),
                    )
                    .into_any_element(),
            );
        }
        items.push(
            self.setting(
                "resetAll",
                "resetSettingsHint",
                s.button("reset-settings", "", self.t("reset"), Kind::Danger)
                    .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Reset, cx))),
            )
            .into_any_element(),
        );
        self.section(3, self.group(items))
    }

    pub(super) fn reset_settings(&mut self, cx: &mut Context<Self>) {
        if self.connection.temp_on {
            self.toggle_temp(cx);
        }
        self.prefs = Preferences::default();
        if cfg!(target_os = "macos") {
            self.prefs.install_menu(cx);
        }
        if self.recording {
            self.start_spool();
        }
        self.pd.resume();
        self.sync_pd_capture();
        self.chart.reset_view();
        self.change_rate(self.prefs.rate(), cx);
        self.clear_background(cx);
        self.save(cx);
    }

    fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.settings.checking {
            return;
        }
        self.settings.checking = true;
        self.settings.update = None;
        cx.notify();
        self.work(
            cx,
            || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| {
                        crate::app_error::AppError::new("updateCheckFailed", e.to_string())
                    })?
                    .block_on(updates::check_for_updates())
            },
            |this, result, cx| {
                this.settings.checking = false;
                match result {
                    Ok(update) => this.settings.update = Some(update),
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
            },
        );
    }

    fn project(&mut self, page: ProjectPage, cx: &mut Context<Self>) {
        let tag = self.settings.update.as_ref().and_then(|v| v.tag.as_deref());
        match updates::project_url(page, tag) {
            Ok(url) => cx.open_url(&url),
            Err(e) => self.alert(self.prefs.error(&e), cx),
        }
    }

    fn about_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut buttons = row()
            .reveal_on_tab(&self.settings.scroll)
            .gap(s.p(6.))
            .flex_wrap()
            .child(
                s.button("project", "arrow-export", self.t("openGitHub"), Kind::Plain)
                    .on_click(
                        cx.listener(|this, _, _, cx| this.project(ProjectPage::Repository, cx)),
                    ),
            )
            .child(
                s.button(
                    "check",
                    "arrow-clockwise",
                    self.t(if self.settings.checking {
                        "checkingUpdates"
                    } else {
                        "checkUpdates"
                    }),
                    Kind::Plain,
                )
                .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx))),
            )
            .child(
                s.button(
                    "licenses",
                    "list",
                    self.t("openSourceLicenses"),
                    Kind::Plain,
                )
                .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Licenses, cx))),
            );
        if let Some(update) = &self.settings.update {
            let status = match update.status {
                UpdateStatus::Current => self.t("updateCurrent"),
                UpdateStatus::NoRelease => self.t("updateNoRelease"),
                UpdateStatus::Available => {
                    buttons = buttons.child(
                        s.button(
                            "release",
                            "arrow-download",
                            self.t("downloadUpdate"),
                            Kind::Primary,
                        )
                        .on_click(
                            cx.listener(|this, _, _, cx| this.project(ProjectPage::Release, cx)),
                        ),
                    );
                    self.t("updateAvailable").replace(
                        "{version}",
                        update.latest_version.as_deref().unwrap_or_default(),
                    )
                }
            };
            buttons = buttons.child(s.label(status));
        }
        self.section(
            4,
            self.group([
                col()
                    .p(s.p(16.))
                    .gap(s.p(12.))
                    .child(
                        row()
                            .gap(s.p(12.))
                            .child(img(shell::APP_ICON.clone()).size(s.p(44.)).flex_none())
                            .child(
                                col()
                                    .gap(s.p(2.))
                                    .child(
                                        row()
                                            .gap(s.p(8.))
                                            .child(s.heading("laPower").text_size(s.p(17.)))
                                            .child(
                                                s.badge(env!("CARGO_PKG_VERSION"), s.muted)
                                                    .font_family(self.mono())
                                                    .font_features(tabular_features()),
                                            )
                                            .child(
                                                s.label("GPUI")
                                                    .text_size(s.p(11.5))
                                                    .text_color(s.faint),
                                            ),
                                    )
                                    .child(s.label(self.t("aboutDescription")).text_size(s.p(12.))),
                            ),
                    )
                    .child(buttons)
                    .into_any_element(),
                col()
                    .px(s.p(16.))
                    .py(s.p(12.))
                    .gap(s.p(4.))
                    .child(
                        s.label("Copyright (C) 2026 KHWLGH  ·  GPL-3.0-only")
                            .text_size(s.p(11.5))
                            .text_color(s.ink),
                    )
                    .children(
                        ["aboutOwnership", "aboutProtocolLicenses", "aboutGplNotice"]
                            .map(|k| s.label(self.t(k)).text_size(s.p(11.5))),
                    )
                    .into_any_element(),
            ]),
        )
    }

    pub(super) fn sync_settings_nav(&mut self) {
        let scroll = &self.settings.scroll;
        self.settings.active = if scroll.max_offset().y > px(0.)
            && scroll.offset().y + scroll.max_offset().y < px(1.)
        {
            SECTIONS.len() - 1
        } else {
            scroll.top_item()
        };
    }

    pub(super) fn settings_view(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let vertical = self.size.width >= 980.;
        let small = self.size.width
            < if self.prefs.locale == "en" {
                815.
            } else {
                680.
            };
        let active_bg = if s.dark { s.surface } else { s.hover };
        let mut nav = div()
            .id("settings-nav")
            .flex()
            .flex_none()
            .bg(s.chrome)
            .gap(s.p(2.))
            .when(vertical, |b| {
                b.flex_col()
                    .w(s.p(208.))
                    .h_full()
                    .px(s.p(10.))
                    .py(s.p(14.))
                    .border_r_1()
                    .border_color(s.line)
                    .child(s.section_label(self.t("settings")).px(s.p(10.)).mb(s.p(6.)))
            })
            .when(!vertical, |b| {
                b.w_full()
                    .px(s.p(10.))
                    .py(s.p(6.))
                    .border_b_1()
                    .border_color(s.line)
                    .overflow_x_scroll()
            });
        for (i, key) in SECTIONS.iter().enumerate() {
            let selected = self.settings.active == i;
            let name = if !small || selected {
                self.t(key)
            } else {
                String::new()
            };
            nav = nav.child(
                row()
                    .id(*key)
                    .flex_none()
                    .h(s.p(if vertical { 31. } else { 28. }))
                    .px(s.p(if name.is_empty() { 7. } else { 10. }))
                    .gap(s.p(8.))
                    .rounded(s.p(6.))
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .text_size(s.p(12.5))
                    .text_color(if selected { s.ink } else { s.muted })
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .whitespace_nowrap()
                    .when(vertical, |b| b.w_full().justify_start())
                    .when(!vertical, |b| b.justify_center())
                    .when(selected, |b| b.bg(active_bg))
                    .hover(move |b| b.bg(s.hover).text_color(s.ink))
                    .active(|b| b.opacity(0.76))
                    .focus_visible(move |b| b.bg(s.tint).text_color(s.hot))
                    .child(s.icon(SECTION_ICONS[i], 14.).text_color(if selected {
                        s.ink
                    } else {
                        s.muted
                    }))
                    .when(!name.is_empty(), |b| b.child(name))
                    .tooltip(shell::tip(self.t(key)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let scroll = &this.settings.scroll;
                        if let (Some(first), Some(section)) =
                            (scroll.bounds_for_item(0), scroll.bounds_for_item(i))
                        {
                            scroll.set_offset(point(px(0.), first.top() - section.top()));
                        }
                        this.settings.active = i;
                        cx.notify();
                    })),
            );
        }
        div()
            .flex()
            .min_h_0()
            .flex_1()
            .when(!vertical, |b| b.flex_col())
            .child(nav)
            .child(
                col()
                    .id("settings-sections")
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.settings.scroll)
                    .px(s.p(if vertical { 24. } else { 12. }))
                    .py(s.p(if vertical { 20. } else { 12. }))
                    .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
                        if event.keystroke.key == "tab" {
                            this.sync_settings_nav();
                            cx.notify();
                        }
                    }))
                    .on_scroll(cx.listener(|_, _, window, cx| {
                        let view = cx.weak_entity();
                        window.defer(cx, move |_, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.sync_settings_nav();
                                cx.notify();
                            });
                        });
                    }))
                    .child(self.appearance_settings(cx))
                    .child(self.recording_settings(cx))
                    .child(self.shortcut_settings(cx))
                    .child(self.recovery_settings(cx))
                    .child(self.about_settings(cx)),
            )
            .child(s.scrollbar(&self.settings.scroll, cx))
    }

    pub(super) fn load_fonts(&mut self, cx: &mut Context<Self>) {
        if self.settings.loading_fonts || !self.settings.fonts.is_empty() {
            return;
        }
        self.settings.loading_fonts = true;
        self.work(cx, fonts::enumerate_system_fonts, |this, result, cx| {
            this.settings.loading_fonts = false;
            match result {
                Ok(fonts) => {
                    this.settings.fonts = fonts;
                    this.filter_fonts(cx);
                }
                Err(e) => this.alert(this.prefs.error(&e), cx),
            }
        });
    }

    fn font_name<'a>(&self, info: &'a SystemFontInfo) -> &'a str {
        match self.prefs.locale {
            "zh-CN" => info.zh_cn.as_deref(),
            "zh-TW" => info.zh_tw.as_deref(),
            "ja" => info.ja.as_deref(),
            _ => None,
        }
        .unwrap_or(&info.family)
    }

    pub(super) fn filter_fonts(&mut self, cx: &mut Context<Self>) {
        let Some(Panel::Font(key)) = self.panel else {
            return;
        };
        let query = self.value("fontSearch", cx).trim().to_lowercase();
        let mut matches = Vec::new();
        if query.is_empty() {
            matches.push(None);
        }
        for (index, info) in self.settings.fonts.iter().enumerate() {
            let supported = match key {
                "cjkFont" => info.has_cjk,
                "jaFont" => info.has_ja,
                _ => info.has_latin,
            };
            if supported
                && (query.is_empty()
                    || info.family.to_lowercase().contains(&query)
                    || self.font_name(info).to_lowercase().contains(&query))
            {
                matches.push(Some(index));
            }
        }
        self.settings.font_cursor = matches
            .iter()
            .position(|index| {
                index.map_or("", |i| &self.settings.fonts[i].family) == self.prefs.text(key)
            })
            .unwrap_or(0);
        self.settings
            .font_scroll
            .scroll_to_item(self.settings.font_cursor, ScrollStrategy::Center);
        self.settings.font_matches = matches;
        cx.notify();
    }

    pub(super) fn font_key(&mut self, field: &str, key: &str, cx: &mut Context<Self>) {
        let settings = &mut self.settings;
        let Some(&index) = settings.font_matches.get(settings.font_cursor) else {
            return;
        };
        if key == "enter" {
            let family = index
                .map(|i| settings.fonts[i].family.clone())
                .unwrap_or_default();
            self.set(field, family, cx);
            self.dismiss(cx);
            return;
        }
        if key == "up" {
            settings.font_cursor = settings.font_cursor.saturating_sub(1);
        } else {
            settings.font_cursor = (settings.font_cursor + 1).min(settings.font_matches.len() - 1);
        }
        settings
            .font_scroll
            .scroll_to_item(settings.font_cursor, ScrollStrategy::Center);
        cx.notify();
    }

    pub(super) fn font_list(&mut self, key: &'static str, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let editor = self.field(
            "fontSearch",
            "",
            self.t("fontSearch"),
            334_f32.min(self.size.width - 42.),
            cx,
        );
        let page = col().gap(s.p(6.)).child(editor);
        let count = self.settings.font_matches.len();
        if count == 0 {
            return page.child(s.label(if self.settings.loading_fonts {
                "…".to_owned()
            } else {
                self.t("optionSearchEmpty")
            }));
        }
        let available = self
            .form
            .anchor
            .map(|anchor| self.popup_height(anchor))
            .unwrap_or(s.p(self.size.height));
        let height = s
            .p(count as f32 * 28.)
            .min(s.p(336.))
            .min(available - s.p(58.))
            .max(s.p(28.));
        page.child(
            uniform_list(
                "fonts",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let info = this.settings.font_matches[i]
                                .map(|index| &this.settings.fonts[index]);
                            let family = info.map(|font| font.family.clone()).unwrap_or_default();
                            let label = info.map_or_else(
                                || this.t("fontDefault"),
                                |font| this.font_name(font).to_owned(),
                            );
                            let selected = this.prefs.text(key) == family;
                            row()
                                .id(("font", i))
                                .h(s.p(28.))
                                .w_full()
                                .px(s.p(8.))
                                .rounded(s.p(4.))
                                .text_size(s.p(12.5))
                                .text_color(if selected { s.hot } else { s.ink })
                                .cursor_pointer()
                                .when(i == this.settings.font_cursor, |b| b.bg(s.hover))
                                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                                    if *hovered && i != this.settings.font_cursor {
                                        this.settings.font_cursor = i;
                                        cx.notify();
                                    }
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .when(info.is_some(), |b| b.font_family(family.clone()))
                                        .child(label),
                                )
                                .when(selected, |b| b.child(div().text_color(s.hot).child("✓")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set(key, family.clone(), cx);
                                    this.dismiss(cx);
                                }))
                        })
                        .collect()
                }),
            )
            .h(height)
            .track_scroll(&self.settings.font_scroll),
        )
        .child(s.scrollbar(&self.settings.font_scroll.0.borrow().base_handle, cx))
    }

    pub(super) fn licenses(&mut self, selected: Option<usize>, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let components = LEGAL["components"].as_array().unwrap();
        let mut result = col().gap(s.p(5.));
        if let Some(id) = selected {
            let item = if id == 0 {
                &LEGAL["project"]
            } else {
                &components[id - 1]
            };
            let docs = item["documents"]
                .as_array()
                .expect("embedded license documents");
            let selected = self.settings.document.get(&id).copied().unwrap_or_default();
            let doc = &docs[selected];
            let text = LEGAL["texts"][doc["textId"].as_str().unwrap()]
                .as_str()
                .unwrap();
            let paths = docs
                .iter()
                .map(|d| d["path"].as_str().unwrap_or_default().to_owned())
                .collect::<Vec<_>>();
            let title = paths[selected].clone();
            let controls = row()
                .gap(s.p(8.))
                .flex_none()
                .child(
                    s.button("back", "arrow-left", "", Kind::Flat)
                        .tooltip(shell::tip(self.t("openSourceLicenses")))
                        .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Licenses, cx))),
                )
                .child(if paths.len() > 1 {
                    self.select_button("legalDocument", title.clone(), true)
                        .flex_1()
                        .tooltip(shell::tip(title))
                        .on_popup(cx, move |this, anchor, cx| {
                            this.show_menu(
                                "legalDocument",
                                anchor,
                                paths.clone(),
                                Some(selected),
                                cx,
                                move |this, index, _| {
                                    this.settings.document.insert(id, index);
                                },
                            );
                        })
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(title)
                        .into_any_element()
                })
                .child(
                    s.button("copy-license", "", self.t("copy"), Kind::Plain)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.copy_text(text.to_owned(), cx)),
                        ),
                );
            let mono = self.mono();
            let scroll = self
                .settings
                .license_scroll
                .entry((id, selected))
                .or_default();
            result = result
                .child(controls)
                .child(
                    div()
                        .id(("license-document", selected))
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .h(s.p((self.size.height - 180.).clamp(64., 530.)))
                        .mt(s.p(6.))
                        .p(s.p(12.))
                        .bg(s.plot_bg)
                        .border_1()
                        .border_color(s.line)
                        .rounded(s.p(6.))
                        .font_family(mono)
                        .text_size(s.p(12.))
                        .child(text.to_owned()),
                )
                .child(s.scrollbar(scroll, cx));
        } else {
            result = result
                .child(s.label(self.t("runtimeComponentsHint")))
                .child(
                    s.button(
                        "project-license",
                        "",
                        self.t("projectLicenses"),
                        Kind::Plain,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.open(Panel::License(0), cx))),
                );
            let list = uniform_list(
                "components",
                components.len(),
                cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let item = &components[i];
                            let info = |key: &str| item[key].as_str().unwrap_or("");
                            let label = format!(
                                "{}   {}   ·   {}",
                                info("name"),
                                info("version"),
                                info("license")
                            );
                            s.button(("license", i), "", label, Kind::Flat)
                                .w_full()
                                .justify_start()
                                .truncate()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open(Panel::License(i + 1), cx)
                                }))
                        })
                        .collect()
                }),
            )
            .h(s.p((self.size.height - 218.).min(440.)))
            .track_scroll(&self.settings.component_scroll);
            result = result
                .child(list)
                .child(s.scrollbar(&self.settings.component_scroll.0.borrow().base_handle, cx));
        }
        result
    }
}

pub(super) fn numeric_bounds(key: &str) -> (f64, f64, f64) {
    match key {
        "recordLimitMb" => (64., 8192., 64.),
        "uiScalePercent" => (50., 200., 5.),
        "backgroundBlur" => (0., 40., 1.),
        "backgroundOpacity" => (0., 100., 1.),
        _ => (0., 100., 5.),
    }
}
