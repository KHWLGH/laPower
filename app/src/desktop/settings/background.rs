// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::app_error::AppError;
use image::{ImageFormat, ImageReader, Limits};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

const EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

fn folder() -> Result<PathBuf, AppError> {
    let root = if std::env::var_os("LAPOWER_PROFILE_DIR").is_some() {
        preferences::profile(false).ok()
    } else {
        dirs::config_dir().map(|d| d.join("io.github.khwlgh.lapower"))
    };
    root.map(|d| d.join("custom-background"))
        .ok_or_else(|| AppError::new("backendFailure", "config directory unavailable"))
}

fn failure(detail: impl ToString) -> AppError {
    AppError::new("customBackgroundInvalid", detail.to_string())
}

fn clear(except: Option<&Path>) -> Result<(), AppError> {
    let folder = folder()?;
    for ext in EXTENSIONS {
        let path = folder.join(format!("background.{ext}"));
        if except != Some(&path) && path.is_file() {
            std::fs::remove_file(path).map_err(failure)?;
        }
    }
    Ok(())
}

fn decode(path: &Path, save: bool, blur: f32) -> Result<Arc<RenderImage>, AppError> {
    const MAX_BYTES: u64 = 25 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(failure)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(failure)?;
    if bytes.is_empty() || bytes.len() > MAX_BYTES as usize {
        return Err(AppError::message("customBackgroundTooLarge", []));
    }
    let format = image::guess_format(&bytes).map_err(failure)?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
    ) || ImageFormat::from_path(path).ok() != Some(format)
    {
        return Err(AppError::message("customBackgroundUnsupported", []));
    }
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let original = reader.decode().map_err(failure)?;
    let mut image = if original.width() > 3840 || original.height() > 2160 {
        original.thumbnail(3840, 2160)
    } else {
        original
    };
    if blur > 0. {
        image = image.fast_blur(blur);
    }
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    if save {
        let folder = folder()?;
        std::fs::create_dir_all(&folder).map_err(failure)?;
        let target = folder.join(format!("background.{}", format.extensions_str()[0]));
        let mut tmp = tempfile::NamedTempFile::new_in(folder).map_err(failure)?;
        std::io::Write::write_all(&mut tmp, &bytes).map_err(failure)?;
        tmp.as_file().sync_all().map_err(failure)?;
        tmp.persist(&target).map_err(failure)?;
        clear(Some(&target))?;
    }
    Ok(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

impl Desktop {
    fn replace_background(&mut self, next: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(previous) = std::mem::replace(&mut self.settings.background, next) {
            cx.drop_image(previous, None);
        }
    }

    pub(in crate::desktop) fn background(&self) -> Option<impl IntoElement> {
        let opacity = self.slider_value("backgroundOpacity").clamp(0., 100.) as f32 / 100.;
        if opacity <= 0. {
            return None;
        }
        self.settings.background.as_ref().map(|image| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .overflow_hidden()
                .child(
                    img(image.clone())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(opacity),
                )
        })
    }

    pub(in crate::desktop) fn load_background(&mut self, cx: &mut Context<Self>) {
        self.settings.image_id += 1;
        let id = self.settings.image_id;
        let blur = self.prefs.number("backgroundBlur").clamp(0., 40.) as f32;
        self.work(
            cx,
            move || {
                let folder = folder()?;
                EXTENSIONS
                    .iter()
                    .map(|ext| folder.join(format!("background.{ext}")))
                    .find(|p| p.is_file())
                    .map(|path| decode(&path, false, blur))
                    .transpose()
            },
            move |this, result, cx| {
                if this.settings.image_id != id {
                    return;
                }
                match result {
                    Ok(bg) => this.replace_background(bg, cx),
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
            },
        );
    }

    pub(super) fn choose_background(&mut self, cx: &mut Context<Self>) {
        if self.settings.background_busy {
            return;
        }
        self.settings.background_busy = true;
        cx.notify();
        let picker = rfd::AsyncFileDialog::new()
            .set_title(self.t("chooseBackgroundTitle"))
            .add_filter(self.t("imageFilter"), &EXTENSIONS);
        cx.spawn(async move |this, cx| {
            let result = picker.pick_file().await;
            let _ = this.update(cx, |this, cx| {
                let Some(file) = result else {
                    this.settings.background_busy = false;
                    cx.notify();
                    return;
                };
                this.settings.image_id += 1;
                let id = this.settings.image_id;
                let blur = this.prefs.number("backgroundBlur").clamp(0., 40.) as f32;
                this.work(
                    cx,
                    move || decode(file.path(), true, blur),
                    move |this, result, cx| {
                        this.settings.background_busy = false;
                        if this.settings.image_id != id {
                            if result.is_ok() {
                                this.load_background(cx);
                            }
                            return;
                        }
                        match result {
                            Ok(image) => {
                                this.replace_background(Some(image), cx);
                                this.alert(this.t("customBackgroundSaved"), cx);
                            }
                            Err(e) => this.alert(this.prefs.error(&e), cx),
                        }
                    },
                );
            });
        })
        .detach();
    }

    pub(super) fn clear_background(&mut self, cx: &mut Context<Self>) {
        if self.settings.background_busy {
            return;
        }
        self.settings.background_busy = true;
        self.settings.image_id += 1;
        self.work(
            cx,
            || clear(None),
            |this, result, cx| {
                this.settings.background_busy = false;
                match result {
                    Ok(()) => this.replace_background(None, cx),
                    Err(e) => this.alert(this.prefs.error(&e), cx),
                }
            },
        );
    }
}
