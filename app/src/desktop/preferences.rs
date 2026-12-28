// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::app_error::AppError;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const IDENTIFIER: &str = "io.github.khwlgh.lapower";

type Messages = BTreeMap<String, String>;

pub(super) static DEFAULTS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../../assets/defaults.json")).unwrap());

fn messages(locale: &str) -> &'static Messages {
    macro_rules! catalog {
        ($locale:literal) => {{
            static MESSAGES: LazyLock<Messages> = LazyLock::new(|| {
                serde_json::from_str(include_str!(concat!(
                    "../../../assets/locales/",
                    $locale,
                    ".json"
                )))
                .unwrap()
            });
            &*MESSAGES
        }};
    }
    match locale {
        "zh-CN" => catalog!("zh-CN"),
        "zh-TW" => catalog!("zh-TW"),
        "ja" => catalog!("ja"),
        _ => catalog!("en"),
    }
}

// A script tag takes precedence over region.
pub(super) static SYSTEM_LANGUAGE: LazyLock<&str> = LazyLock::new(|| {
    let locale = crate::locale::system_locale().trim().to_ascii_lowercase();
    let tag = locale.split(['.', '@']).next().unwrap_or_default();
    let mut parts = tag.split(['-', '_']);
    let language = parts.next();
    if !parts.clone().all(|part| {
        (2..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    }) {
        return "en";
    }
    match language {
        Some("ja") => "ja",
        Some("zh") if parts.clone().any(|p| p == "hans") => "zh-CN",
        Some("zh") if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => "zh-TW",
        Some("zh") => "zh-CN",
        _ => "en",
    }
});

pub(super) fn profile(cache: bool) -> io::Result<PathBuf> {
    if let Some(root) = std::env::var_os("LAPOWER_PROFILE_DIR").filter(|s| !s.is_empty()) {
        return Ok(PathBuf::from(root).join(if cache { "cache" } else { "data" }));
    }
    let base = if cache {
        dirs::cache_dir()
    } else {
        dirs::data_dir()
    };
    base.map(|p| p.join(IDENTIFIER))
        .ok_or_else(|| io::Error::other("app data directory unavailable"))
}

enum StoredError {
    Io(io::Error),
    Invalid(io::Error),
}

fn read_stored(path: &Path) -> Result<Value, StoredError> {
    let bytes = match std::fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(StoredError::Io(e)),
        Ok(bytes) => bytes,
    };
    let doc: Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(e) => return Err(StoredError::Invalid(e.into())),
    };
    if !doc.is_object() {
        let err = io::Error::other("invalid settings.json");
        return Err(StoredError::Invalid(err));
    }
    Ok(doc)
}

fn merge(default: &mut Value, saved: &Value) {
    if let (Some(dest), Some(source)) = (default.as_object_mut(), saved.as_object()) {
        for (key, value) in source {
            merge(dest.entry(key.clone()).or_insert(Value::Null), value);
        }
    } else if default.is_null() || std::mem::discriminant(default) == std::mem::discriminant(saved)
    {
        *default = saved.clone();
    }
}

#[derive(Clone)]
pub(super) struct Preferences {
    pub values: Value,
    pub locale: &'static str,
}

impl Default for Preferences {
    fn default() -> Self {
        let mut prefs = Self {
            values: DEFAULTS.clone(),
            locale: "en",
        };
        prefs.update_locale();
        prefs
    }
}

impl Preferences {
    pub fn install_menu(&self, cx: &App) {
        cx.set_menus([Menu::new("laPower").items([
            MenuItem::action(format!("{}…", self.t("settings")), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(self.t("menuQuit"), QuitApplication),
        ])]);
    }

    fn load_from(path: &Path) -> io::Result<Self> {
        let doc = match read_stored(path) {
            Ok(doc) => doc,
            Err(StoredError::Io(e) | StoredError::Invalid(e)) => return Err(e),
        };
        Ok(Self::from_saved(&doc["appSettings"]))
    }

    pub fn load() -> io::Result<Self> {
        Self::load_from(&profile(false)?.join("settings.json"))
    }

    fn from_saved(saved: &Value) -> Self {
        let mut prefs = Self::default();
        merge(&mut prefs.values, saved);
        // Older versions shipped two opposite default offsets for the power
        // trace. Only migrate user adjustments.
        if saved["chartCurveNudge"].is_null() {
            let (offset, default_power) = if saved["chartCurveShift"].is_object() {
                (&saved["chartCurveShift"], 18.)
            } else {
                (&saved["chartCurveOffset"], -18.)
            };
            let preset = offset["power"].as_f64() == Some(default_power)
                && ["voltage", "current", "temp"]
                    .iter()
                    .all(|key| offset[*key].as_f64() == Some(0.));
            if !preset {
                merge(&mut prefs.values["chartCurveNudge"], offset);
            }
        }
        for channel in &SIGNALS[..4] {
            for (key, min, max) in [("chartCurveNudge", -35., 35.), ("chartLineWidths", 0.5, 6.)] {
                if let Some(value) = prefs.values[key][*channel].as_f64() {
                    prefs.values[key][*channel] = value.clamp(min, max).into();
                }
            }
        }
        if !saved["recordingTempSpool"].is_boolean() {
            prefs.values["recordingTempSpool"] = (saved["autoSaveRecording"] != false).into();
        }
        prefs.values["autoSaveRecording"] = prefs.flag("recordingTempSpool").into();
        if !saved["backgroundOpacity"].is_number() {
            if let Some(value) = saved["backgroundTransparency"].as_f64() {
                prefs.values["backgroundOpacity"] = (100. - value.clamp(0., 100.)).into();
            }
        }
        prefs.update_locale();
        prefs
    }

    fn save_to(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let path = folder.join("settings.json");
        let mut doc = match read_stored(&path) {
            Ok(doc) => doc,
            Err(StoredError::Invalid(_)) => Value::Object(serde_json::Map::new()),
            Err(StoredError::Io(e)) => return Err(e),
        };
        doc["appSettings"] = self.values.clone();
        let mut tmp = tempfile::NamedTempFile::new_in(folder)?;
        {
            let mut writer = io::BufWriter::new(&mut tmp);
            serde_json::to_writer_pretty(&mut writer, &doc)?;
            writer.flush()?;
        }
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(&profile(false)?)
    }

    pub fn update_locale(&mut self) {
        self.locale = match self.text("language") {
            "zh-CN" => "zh-CN",
            "zh-TW" => "zh-TW",
            "ja" => "ja",
            "en" => "en",
            _ => *SYSTEM_LANGUAGE,
        };
    }

    pub fn t(&self, key: &str) -> String {
        messages(self.locale)
            .get(key)
            .or_else(|| messages("en").get(key))
            .cloned()
            .unwrap_or_else(|| key.to_owned())
    }

    pub fn error(&self, error: &AppError) -> String {
        let mut text = self.t(error.code);
        for (key, value) in &error.params {
            text = text.replace(&format!("{{{key}}}"), value);
        }
        if let Some(detail) = &error.detail {
            if text.contains("{detail}") {
                text = text.replace("{detail}", detail);
            } else {
                text.push_str(&format!("\n{detail}"));
            }
        }
        text
    }

    pub fn flag(&self, key: &str) -> bool {
        self.values[key].as_bool().unwrap_or(false)
    }
    pub fn text(&self, key: &str) -> &str {
        self.values[key].as_str().unwrap_or_default()
    }
    pub fn number(&self, key: &str) -> f64 {
        self.values[key].as_f64().unwrap_or_default()
    }
    pub fn rate(&self) -> u64 {
        (self.number("sampleRate").round() as u64).clamp(1, 60_000)
    }
    pub fn limit(&self) -> usize {
        (self.number("recordLimitMb").round() as usize).clamp(64, 8192)
    }

    pub fn channels(&self) -> [bool; 8] {
        [
            "showVoltage",
            "showCurrent",
            "showPower",
            "showTemp",
            "showDpDn",
            "showDpDn",
            "showCc",
            "showCc",
        ]
        .map(|key| self.flag(key))
    }

    pub fn limits(&self, temperature_on: bool) -> crate::events::Limits {
        let ap = &self.values["autoPause"];
        let auto_pause = ap["enabled"].as_bool().filter(|v| *v).and_then(|_| {
            let channel = ["voltage", "current", "power"]
                .iter()
                .position(|x| *x == ap["basis"].as_str().unwrap_or(""))?;
            Some((
                channel,
                ap["condition"].as_f64()?,
                ap["duration"].as_f64()?.max(0.),
            ))
        });
        crate::events::Limits {
            limit_mb: self.limit(),
            signed: self.flag("signedCurrent"),
            auto_pause,
            device_temp: temperature_on && self.text("tempSource") == "device",
        }
    }
}

impl Desktop {
    pub(super) fn t(&self, key: &str) -> String {
        self.prefs.t(key)
    }

    pub(super) fn set(&mut self, key: &str, value: impl Into<Value>, cx: &mut Context<Self>) {
        self.prefs.values[key] = value.into();
        if key == "recordingTempSpool" {
            self.prefs.values["autoSaveRecording"] = self.prefs.flag(key).into();
        }
        if key == "language" {
            self.prefs.update_locale();
            if cfg!(target_os = "macos") {
                self.prefs.install_menu(cx);
            }
        }
        self.save(cx);
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        self.feed
            .capture
            .lock()
            .unwrap()
            .set_limits(self.prefs.limits(self.connection.temp_on));
        self.save_id += 1;
        let revision = self.save_id;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(350))
                .await;
            let _ = this.update(cx, |this, cx| {
                if revision != this.save_id || this.closing {
                    return;
                }
                let prefs = this.prefs.clone();
                let saved = this.saved.clone();
                this.work(
                    cx,
                    move || saved.write(revision, &prefs),
                    |this, result, cx| {
                        if let Err(e) = result {
                            this.alert(format!("{}\n{e}", this.t("settingsWriteFailed")), cx);
                        }
                    },
                );
            });
        })
        .detach();
    }
}

#[derive(Default)]
pub(super) struct Saved(std::sync::Mutex<u64>);

impl Saved {
    pub fn write(&self, revision: u64, prefs: &Preferences) -> io::Result<()> {
        let mut last = self.0.lock().unwrap();
        if *last < revision {
            prefs.save()?;
            *last = revision;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Preferences;
    use serde_json::json;

    #[test]
    fn older_settings_keep_custom_offsets_and_recording_recovery_choices() {
        for (field, power) in [("chartCurveShift", 18), ("chartCurveOffset", -18)] {
            let mut settings = json!({
                "language":"zh-TW", "autoSaveRecording":false, "backgroundTransparency":34,
                "shortcuts":{"record":"R"}, "futureSetting":{"data":17},
                (field):{"voltage":0,"current":0,"power":power,"temp":0}
            });
            let prefs = Preferences::from_saved(&settings);
            assert_eq!(prefs.locale, "zh-TW");
            assert_ne!(prefs.t("settings"), "settings");
            assert_eq!(prefs.values["chartCurveNudge"]["power"].as_f64(), Some(0.));
            assert!(!prefs.flag("recordingTempSpool"));
            assert_eq!(prefs.number("backgroundOpacity"), 66.);
            assert_eq!(prefs.values["shortcuts"]["record"], "R");
            assert_eq!(prefs.values["shortcuts"]["mark"], "M");
            assert_eq!(prefs.values["futureSetting"]["data"], 17);
            settings[field]["power"] = 25.into();
            settings["recordingTempSpool"] = true.into();
            let adjusted = Preferences::from_saved(&settings);
            assert_eq!(
                adjusted.values["chartCurveNudge"]["power"].as_f64(),
                Some(25.)
            );
            assert!(adjusted.flag("autoSaveRecording"));
        }
    }

    #[test]
    fn save_recovers_from_corrupted_or_non_object_settings_json() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for bad in ["{", "[]", "null", "42"] {
            std::fs::write(&path, bad).unwrap();
            assert!(Preferences::load_from(&path).is_err());

            let mut prefs = Preferences::default();
            prefs.values["language"] = "en".into();
            prefs.update_locale();
            prefs.save_to(dir.path()).unwrap();

            let loaded = Preferences::load_from(&path).unwrap();
            assert_eq!(loaded.locale, "en");
        }

        std::fs::write(&path, r#"{"extra": 42, "appSettings": {}}"#).unwrap();
        let prefs = Preferences::default();
        prefs.save_to(dir.path()).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let raw: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(raw["extra"], 42);
    }
}
