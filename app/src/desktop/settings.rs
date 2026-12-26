// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
mod background;

use super::*;
use crate::fonts::{self, SystemFontInfo};
use crate::updates::{self, ProjectPage, UpdateStatus};
use shell::SHORTCUTS;
use std::sync::LazyLock;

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
    active: usize,
    fonts: Vec<SystemFontInfo>,
    font_matches: Vec<usize>,
    font_cursor: usize,
    font_scroll: UniformListScrollHandle,
    component_scroll: UniformListScrollHandle,
    pub license_scroll: std::collections::BTreeMap<usize, ScrollHandle>,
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
    fn section(&self, index: usize) -> Div {
        let s = self.skin;
        col()
            .flex_none()
            .min_w_0()
            .mb(s.p(22.))
            .bg(s.panel)
            .border_1()
            .border_color(s.line)
            .rounded(s.p(4.))
            .child(
                row()
                    .h(s.p(45.))
                    .gap(s.p(9.))
                    .px(s.p(18.))
                    .border_b_1()
                    .border_color(s.line)
                    .child(div().w(s.p(3.)).h(s.p(16.)).bg(s.hot))
                    .child(s.heading(self.t(SECTIONS[index]))),
            )
    }

    pub(super) fn setting(&self, label: &str, hint: &str, control: impl IntoElement) -> Div {
        let s = self.skin;
        row()
            .gap(s.p(15.))
            .px(s.p(18.))
            .py(s.p(13.))
            .flex_none()
            .flex_wrap()
            .border_b_1()
            .border_color(s.grid)
            .child(
                col()
                    .flex_1()
                    .min_w(s.p(160.))
                    .gap(s.p(4.))
                    .child(div().font_weight(FontWeight::MEDIUM).child(self.t(label)))
                    .when(!hint.is_empty(), |b| b.child(s.label(self.t(hint)))),
            )
            .child(control)
    }

    fn switches(
        &self,
        key: &'static str,
        options: &[(&'static str, &str)],
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        row()
            .flex_wrap()
            .gap(s.p(3.))
            .children(options.iter().map(|&(value, label)| {
                let mut caption = self.t(label);
                if key == "language" && value == "auto" {
                    let name = match *preferences::SYSTEM_LANGUAGE {
                        "zh-CN" => "简体中文",
                        "zh-TW" => "繁體中文",
                        "ja" => "日本語",
                        _ => "English",
                    };
                    caption.push_str(&format!(" ({name})"));
                }
                s.button(value, "", caption, active(self.prefs.text(key) == value))
                    .on_click(cx.listener(move |this, _, _, cx| this.set(key, value, cx)))
            }))
    }

    fn stepper(&self, key: &'static str, unit: &'static str, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let value = self.prefs.number(key);
        let adjust = |icon, text, direction: f64| {
            s.button(
                (SharedString::from(key), usize::from(direction > 0.)),
                icon,
                text,
                Kind::Plain,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let (min, max, step) = numeric_bounds(key);
                this.apply_number(key, (value + step * direction).clamp(min, max), cx);
            }))
        };
        row()
            .gap(s.p(2.))
            .child(adjust("subtract", "", -1.))
            .child(
                s.button(key, "", format!("{value} {unit}"), Kind::Flat)
                    .min_w(s.p(90.))
                    .font_family(self.mono())
                    .on_click(cx.listener(move |this, _, _, cx| this.open(Panel::Number(key), cx))),
            )
            .child(adjust("", "+", 1.).w(s.p(30.)))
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

    fn appearance_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut page = self
            .section(0)
            .child(self.setting(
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
            ))
            .child(self.setting(
                "language",
                "languageHint",
                self.switches(
                    "language",
                    &[
                        ("auto", "followSystem"),
                        ("zh-CN", "simplifiedChinese"),
                        ("zh-TW", "traditionalChinese"),
                        ("en", "english"),
                        ("ja", "japanese"),
                    ],
                    cx,
                ),
            ));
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
            page = page.child(
                self.setting(
                    label,
                    &format!("{label}Hint"),
                    row()
                        .gap(s.p(6.))
                        .child(
                            s.button(key, "", text, Kind::Plain)
                                .child(s.icon("chevron-down", 12.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.load_fonts(cx);
                                    this.open(Panel::Font(key), cx);
                                })),
                        )
                        .child(
                            s.button(format!("reset-{key}"), "arrow-clockwise", "", Kind::Flat)
                                .tooltip(shell::tip(self.t("fontReset")))
                                .on_click(cx.listener(move |this, _, _, cx| this.set(key, "", cx))),
                        ),
                ),
            );
        }
        page.child(
            self.setting(
                "fontPreviewUi",
                "fontPreviewCaption",
                div()
                    .font_family(self.mono())
                    .text_size(s.p(18.))
                    .child("20.0000 V   3.0000 A"),
            ),
        )
        .child(
            self.setting(
                "customBackground",
                "customBackgroundHint",
                row()
                    .gap(s.p(5.))
                    .flex_wrap()
                    .child(
                        s.button("choose-bg", "", self.t("chooseBackground"), Kind::Plain)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_background(cx))),
                    )
                    .child(
                        s.button("clear-bg", "", self.t("restoreBackground"), Kind::Flat)
                            .on_click(cx.listener(|this, _, _, cx| this.clear_background(cx))),
                    ),
            ),
        )
        .child(self.setting(
            "backgroundOpacity",
            "backgroundOpacityHint",
            self.stepper("backgroundOpacity", "%", cx),
        ))
        .child(self.setting(
            "backgroundBlur",
            "backgroundBlurHint",
            self.stepper("backgroundBlur", "px", cx),
        ))
        .child(self.setting(
            "uiScale",
            "uiScaleHint",
            self.stepper("uiScalePercent", "%", cx),
        ))
    }

    fn recording_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let mut page = self.section(1).child(
            self.setting(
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
            ),
        );
        for (key, hint) in [
            ("chartAutoLineWidth", ""),
            ("signedCurrent", "signedCurrentHint"),
            ("immediateMarker", "immediateMarkerHint"),
            ("useSystemTime", "useSystemTimeHint"),
        ] {
            page = page.child(self.setting(key, hint, self.flag(key, "", cx)));
        }
        let points = crate::recording::point_limit(self.prefs.limit());
        let expected = shell::duration(points as f64 * self.prefs.rate() as f64 / 1000.);
        page.child(self.setting(
            "recordLimit",
            "recordLimitTitle",
            self.stepper("recordLimitMb", "MB", cx),
        ))
        .child(
            s.label(format!(
                "{}   ·   {}   ·   {expected}",
                self.t("points").replace("{count}", &points.to_string()),
                shell::frequency(self.prefs.rate())
            ))
            .px(s.p(18.))
            .py(s.p(10.)),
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
        let mut page = self
            .section(2)
            .child(s.label(self.t("shortcutHelp")).p(s.p(16.)));
        for (id, label) in SHORTCUTS {
            let binding = self.prefs.values["shortcuts"][id]
                .as_str()
                .unwrap_or_default();
            let text = if binding.is_empty() {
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
            page = page.child(
                self.setting(
                    label,
                    "",
                    row()
                        .gap(s.p(7.))
                        .child(
                            s.button(id, "", text, Kind::Plain)
                                .min_w(s.p(138.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open(Panel::Shortcut(id), cx)
                                })),
                        )
                        .child(
                            s.button(format!("reset-{id}"), "arrow-clockwise", "", Kind::Flat)
                                .tooltip(shell::tip(self.t("shortcutRestore")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.rebind(
                                        id,
                                        Preferences::default().values["shortcuts"][id]
                                            .as_str()
                                            .unwrap_or(""),
                                        cx,
                                    )
                                })),
                        ),
                ),
            );
        }
        page.child(
            s.button("reset-keys", "", self.t("shortcutRestoreAll"), Kind::Flat)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set(
                        "shortcuts",
                        Preferences::default().values["shortcuts"].clone(),
                        cx,
                    )
                })),
        )
    }

    fn recovery_settings(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let count = self.files.recovery_count();
        self.section(3)
            .child(
                self.setting(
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
                ),
            )
            .when(count > 0, |b| {
                b.child(
                    s.button(
                        "recover",
                        "",
                        self.t("recoveryFound")
                            .replace("{count}", &count.to_string()),
                        Kind::Plain,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Recovery, cx))),
                )
            })
            .child(
                self.setting(
                    "resetAll",
                    "resetSettingsHint",
                    s.button("reset-settings", "", self.t("reset"), Kind::Danger)
                        .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Reset, cx))),
                ),
            )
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
        self.section(4).child(
            col()
                .p(s.p(18.))
                .gap(s.p(13.))
                .child(
                    s.heading(format!(
                        "laPower   {}   /   GPUI",
                        env!("CARGO_PKG_VERSION")
                    ))
                    .text_size(s.p(20.)),
                )
                .child(self.t("aboutDescription"))
                .child(buttons)
                .child(s.label("Copyright (C) 2026 KHWLGH   ·   GPL-3.0-only"))
                .children(
                    ["aboutOwnership", "aboutProtocolLicenses", "aboutGplNotice"]
                        .map(|k| s.label(self.t(k))),
                ),
        )
    }

    pub(super) fn settings_view(&self, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let vertical = self.size.width >= 980.;
        let mut nav = div()
            .id("settings-nav")
            .flex()
            .flex_none()
            .bg(s.panel)
            .p(s.p(13.))
            .gap(s.p(5.))
            .when(vertical, |b| {
                b.flex_col().w(s.p(207.)).h_full().border_r_1()
            })
            .when(!vertical, |b| b.w_full().overflow_x_scroll().border_b_1())
            .border_color(s.line);
        for (i, key) in SECTIONS.iter().enumerate() {
            nav = nav.child(
                s.button(*key, "", self.t(key), active(i == self.settings.active))
                    .justify_start()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.settings.scroll.scroll_to_top_of_item(i);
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
                    .px(s.p(if vertical { 34. } else { 16. }))
                    .py(s.p(20.))
                    .child(self.appearance_settings(cx))
                    .child(self.recording_settings(cx))
                    .child(self.shortcut_settings(cx))
                    .child(self.recovery_settings(cx))
                    .child(self.about_settings(cx)),
            )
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
        let query = self.value("fontSearch", cx).to_lowercase();
        let mut matches = Vec::new();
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
                matches.push(index);
            }
        }
        self.settings.font_cursor = matches
            .iter()
            .position(|&index| self.settings.fonts[index].family == self.prefs.text(key))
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
            let family = settings.fonts[index].family.clone();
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
            446_f32.min(self.size.width - 68.),
            cx,
        );
        let page = col().gap(s.p(6.)).child(editor).child(
            s.button("default-font", "", self.t("fontDefault"), Kind::Plain)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set(key, "", cx);
                    this.dismiss(cx);
                })),
        );
        let count = self.settings.font_matches.len();
        if count == 0 {
            return page.child(s.label(if self.settings.loading_fonts {
                "…".to_owned()
            } else {
                self.t("optionSearchEmpty")
            }));
        }
        let height = (count as f32 * 30.).min(390.).min(self.size.height - 202.);
        page.child(
            uniform_list(
                "fonts",
                count,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let info = &this.settings.fonts[this.settings.font_matches[i]];
                            let family = info.family.clone();
                            s.button(
                                ("font", i),
                                "",
                                this.font_name(info).to_owned(),
                                active(i == this.settings.font_cursor),
                            )
                            .justify_start()
                            .truncate()
                            .font_family(family.clone())
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.set(key, family.clone(), cx);
                                    this.dismiss(cx);
                                },
                            ))
                        })
                        .collect()
                }),
            )
            .h(s.p(height))
            .track_scroll(&self.settings.font_scroll),
        )
    }

    pub(super) fn licenses(&self, selected: Option<usize>, cx: &mut Context<Self>) -> Div {
        let s = self.skin;
        let components = LEGAL["components"].as_array().unwrap();
        let mut result = col().gap(s.p(5.));
        if let Some(id) = selected {
            let item = if id == 0 {
                &LEGAL["project"]
            } else {
                &components[id - 1]
            };
            result = result.child(
                s.button(
                    "back",
                    "arrow-left",
                    self.t("openSourceLicenses"),
                    Kind::Flat,
                )
                .justify_start()
                .on_click(cx.listener(|this, _, _, cx| this.open(Panel::Licenses, cx))),
            );
            for doc in item["documents"].as_array().into_iter().flatten() {
                let key = doc["textId"].as_str().unwrap_or_default();
                let text = LEGAL["texts"][key].as_str().unwrap_or_default();
                result = result
                    .child(
                        row()
                            .gap(s.p(8.))
                            .flex_wrap()
                            .child(s.heading(doc["path"].as_str().unwrap_or_default().to_owned()))
                            .child(spacer())
                            .child(
                                s.button(
                                    SharedString::from(key.to_owned()),
                                    "",
                                    self.t("copy"),
                                    Kind::Plain,
                                )
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        text.to_owned(),
                                    ))
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(self.mono())
                            .text_size(s.p(12.))
                            .child(text.to_owned()),
                    );
            }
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
            result = result.child(list);
        }
        result
    }
}

pub(super) fn numeric_bounds(key: &str) -> (f64, f64, f64) {
    match key {
        "recordLimitMb" => (64., 8192., 64.),
        "uiScalePercent" => (50., 200., 5.),
        "backgroundBlur" => (0., 40., 2.),
        _ => (0., 100., 5.),
    }
}
