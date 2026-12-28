// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Capture only the application's own GPUI scene. No instrument or desktop capture is needed.
#[path = "scenario.rs"]
mod scenario;

use super::*;
use crate::video_export::{
    self,
    model::{ImageLayout, ReportType, Theme as ReportTheme},
};
use std::io;
use std::path::{Path, PathBuf};

const LANGUAGES: &[&str] = &["zh-CN", "zh-TW", "en", "ja"];
const DEFAULT_LANGUAGES: &[&str] = &["zh-CN", "en"];
const THEMES: &[&str] = &["light", "dark"];
const PAGES: &[&str] = &[
    "record",
    "pd",
    "trigger",
    "detection",
    "settings",
    "report-image",
    "report-long",
    "report-video",
    "protocol-report",
];

struct Options {
    output: PathBuf,
    languages: Vec<&'static str>,
    themes: Vec<&'static str>,
    pages: Vec<&'static str>,
}

fn choices<'a>(value: &str, allowed: &[&'a str]) -> io::Result<Vec<&'a str>> {
    let mut selected = Vec::new();
    for item in value.split(',') {
        let choice = allowed
            .iter()
            .copied()
            .find(|name| *name == item)
            .ok_or_else(|| {
                io::Error::other(format!(
                    "unknown option {item}, expected one of {allowed:?}"
                ))
            })?;
        if !selected.contains(&choice) {
            selected.push(choice);
        }
    }
    Ok(selected)
}

impl Options {
    fn parse() -> gpui::Result<Self> {
        let mut options = Self {
            output: "output/showcase".into(),
            languages: DEFAULT_LANGUAGES.to_vec(),
            themes: THEMES.to_vec(),
            pages: PAGES.to_vec(),
        };
        let mut args = std::env::args().skip(1);
        while let Some(option) = args.next() {
            let value = args
                .next()
                .ok_or_else(|| io::Error::other(format!("expected value for {option}")))?;
            match option.as_str() {
                "--output" => options.output = PathBuf::from(value),
                "--language" => options.languages = choices(&value, LANGUAGES)?,
                "--theme" => options.themes = choices(&value, THEMES)?,
                "--page" => options.pages = choices(&value, PAGES)?,
                _ => return Err(io::Error::other(format!("unknown option {option}")).into()),
            }
        }
        Ok(options)
    }
}

fn report(view: &Desktop, name: &str, path: &Path) -> gpui::Result<()> {
    let mut options = view.video_options();
    options.theme = if view.prefs.text("theme") == "dark" {
        ReportTheme::Dark
    } else {
        ReportTheme::Light
    };
    let prefs = &view.prefs;
    let detection = view.protocol.report.as_ref().unwrap();
    let meta = view.protocol.scan_meta.clone();
    let mut data = view.data.clone();
    // Windows report rendering initializes its own COM apartment.
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                if name == "protocol-report" {
                    return reports::sheet::save(detection, meta, prefs, &options, path);
                }
                if name == "report-long" {
                    options.image_layout = ImageLayout::Long;
                } else if name == "report-video" {
                    options.report_type = ReportType::Video;
                }
                // Reproduce the eight-marker widescreen limit and the complete long report.
                let last = data.len() - 1;
                data.markers_mut().clear();
                for i in 1..=12 {
                    data.markers_mut()
                        .insert(last * i / 12, format!("{} {i}", prefs.t("reportMarkers")));
                }
                let frame = (options.frames() - 1) / 2;
                let payload = reports::payload::build(&data, false, prefs, options);
                video_export::preview_frame(&payload, frame, path)
            })
            .join()
            .expect("render sample report")
    })
    .map_err(io::Error::other)?;
    Ok(())
}

fn capture(cx: &mut App, handle: WindowHandle<Desktop>, flags: Options) -> gpui::Result<()> {
    // A hidden window inherits the OS cursor position. Keep hover styling out of the samples.
    cx.update_window(handle.into(), |_, window, cx| {
        window.simulate_mouse_move(point(px(-1.), px(-1.)), cx);
    })?;
    handle.update(cx, |view, _, cx| scenario::populate(view, cx))??;
    for language in flags.languages {
        let folder = flags.output.join(language);
        std::fs::create_dir_all(&folder)?;
        for &theme in &flags.themes {
            handle.update(cx, |view, _, _| {
                view.prefs.values["language"] = language.into();
                view.prefs.update_locale();
                view.prefs.values["theme"] = theme.into();
            })?;
            for &name in &flags.pages {
                let path = folder.join(format!("{theme}-{name}.png"));
                if name.contains("report") {
                    report(handle.read(cx)?, name, &path)?;
                } else {
                    handle.update(cx, |view, _, cx| {
                        view.page = match name {
                            "pd" => Page::Pd,
                            "trigger" | "detection" => Page::Protocol,
                            "settings" => Page::Settings,
                            _ => Page::Monitor,
                        };
                        view.protocol.detection = name == "detection";
                        cx.notify();
                    })?;
                    let image = cx.update_window(handle.into(), |_, window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                        window.render_to_image()
                    })??;
                    image.save(&path)?;
                }
                println!("{}", path.display());
            }
        }
    }
    Ok(())
}

fn create(window: &mut Window, cx: &mut App) -> Entity<Desktop> {
    cx.new(|cx| Desktop::create(window, cx))
}

pub fn run() -> gpui::Result<()> {
    let options = Options::parse()?;
    let profile = tempfile::tempdir()?;
    std::env::set_var("LAPOWER_PROFILE_DIR", profile.path());
    let viewport = size(px(1280.), px(800.));
    #[cfg(not(windows))]
    {
        let mut cx = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            Arc::new(Icons),
            gpui_platform::current_headless_renderer,
        );
        let handle = cx.open_window(viewport, create)?;
        cx.update(|cx| capture(cx, handle, options))
    }
    #[cfg(windows)]
    {
        // Direct3D readback uses a window-backed render target.
        let (sender, receiver) = std::sync::mpsc::channel();
        gpui_platform::application()
            .with_assets(Icons)
            .run(move |cx| {
                let task = cx.open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                            None, viewport, cx,
                        ))),
                        titlebar: Some(TitlebarOptions {
                            appears_transparent: true,
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    create,
                );
                cx.spawn(async move |cx| {
                    let result = async {
                        let handle = task.await?;
                        // GPUI defers initial placement for hidden Windows windows. Wait
                        // for the actual client area before laying out the first scene.
                        handle.update(cx, |_, window, _| window.resize(viewport))?;
                        let start = Instant::now();
                        while handle.update(cx, |_, window, _| window.viewport_size())? != viewport
                        {
                            if start.elapsed() > Duration::from_secs(3) {
                                return Err(io::Error::other("cannot set showcase viewport").into());
                            }
                            cx.background_executor()
                                .timer(Duration::from_millis(10))
                                .await;
                        }
                        cx.update(|cx| capture(cx, handle, options))
                    }
                    .await;
                    let _ = sender.send(result);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        receiver.recv()?
    }
}
