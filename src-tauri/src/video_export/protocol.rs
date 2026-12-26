// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Share native text shaping and PNG staging with the measurement report.
use super::model::{VideoOptions, VideoPalette};
use super::scene::{Align, Color, Painter, Palette, Rect};
use std::path::Path;

pub(crate) struct Sheet {
    pub title: String,
    pub metadata: String,
    pub status: String,
    pub context: String,
    pub results: Vec<(String, String, String, bool)>,
    pub pdo_title: String,
    pub pdo_scope: String,
    pub columns: [String; 5],
    pub pdos: Vec<[String; 5]>,
    pub empty: String,
    pub warning: String,
    pub note: String,
    pub overflow: String,
}

impl Sheet {
    pub fn save(
        &self,
        options: &VideoOptions,
        colors: &VideoPalette,
        path: &Path,
    ) -> Result<(), String> {
        options.validate()?;
        let palette = Palette::new(colors)?;
        let staged = super::stage_path(path).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        let result = super::windows::paint_png(options, colors, &staged, |canvas| {
            self.draw(canvas, palette)
        });
        #[cfg(not(windows))]
        let result = super::skia::Canvas::new(options, colors).and_then(|canvas| {
            self.draw(&canvas, palette)?;
            canvas.save_png(&staged)
        });
        if let Err(error) = result {
            let _ = std::fs::remove_file(staged);
            return Err(error);
        }
        super::commit(&staged, path)
    }

    fn draw(&self, canvas: &impl Painter, p: Palette) -> Result<(), String> {
        canvas.clear(p.background);
        canvas.app_icon(Rect::new(48., 36., 68., 68.));
        let put = |s: &str, bounds: Rect, font: usize, color: Color| -> Result<(), String> {
            if canvas.text_width(s, font) > bounds.w {
                return Err(self.overflow.clone());
            }
            canvas.text(s, bounds, font, color, Align::Left);
            Ok(())
        };
        put(&self.title, Rect::new(138., 28., 1010., 62.), 4, p.ink)?;
        put(&self.metadata, Rect::new(138., 85., 1180., 36.), 1, p.muted)?;
        canvas.text(
            &self.status,
            Rect::new(1330., 40., 534., 60.),
            3,
            p.energy,
            Align::Right,
        );
        put(&self.context, Rect::new(52., 128., 1810., 40.), 1, p.ink)?;
        canvas.fill(Rect::new(48., 184., 875., 748.), p.card);
        canvas.fill(Rect::new(944., 184., 928., 748.), p.card);
        let mut top = 199.;
        for (label, state, detail, yes) in &self.results {
            let mut lines = Vec::new();
            let mut line = String::new();
            for part in detail.split("  ·  ") {
                let candidate = if line.is_empty() {
                    part.to_owned()
                } else {
                    format!("{line}  ·  {part}")
                };
                if canvas.text_width(&candidate, 0) > 520. && !line.is_empty() {
                    lines.push(line);
                    line = part.to_owned();
                } else {
                    line = candidate;
                }
            }
            lines.push(line);
            let h = 38. + (lines.len() - 1) as f32 * 26.;
            if top + h > 928. {
                return Err(self.overflow.clone());
            }
            let ink = if *yes { p.energy } else { p.muted };
            canvas.dot(73., top + 19., 4., ink);
            put(label, Rect::new(90., top, 134., 38.), 1, p.ink)?;
            put(state, Rect::new(228., top, 142., 38.), 0, ink)?;
            for (i, line) in lines.into_iter().enumerate() {
                put(
                    &line,
                    Rect::new(378., top + i as f32 * 26., 520., 38.),
                    0,
                    p.muted,
                )?;
            }
            top += h;
            canvas.line(69., top, 900., top, p.border, 1.);
        }
        put(&self.pdo_title, Rect::new(972., 201., 860., 45.), 3, p.ink)?;
        put(
            &self.pdo_scope,
            Rect::new(972., 249., 860., 33.),
            0,
            p.muted,
        )?;
        let row = |cells: &[String; 5], top: f32, h: f32, color: Color| -> Result<(), String> {
            let mut x = 972.;
            for (value, width) in cells.iter().zip([65., 194., 235., 176., 194.]) {
                put(value, Rect::new(x, top, width - 6., h), 1, color)?;
                x += width;
            }
            canvas.line(970., top + h, 1840., top + h, p.border, 1.);
            Ok(())
        };
        row(&self.columns, 293., 42., p.muted)?;
        if self.pdos.is_empty() {
            put(&self.empty, Rect::new(972., 355., 860., 40.), 1, p.muted)?;
        }
        let h = (578. / self.pdos.len().max(1) as f32).min(47.);
        if h < 26. {
            return Err(self.overflow.clone());
        }
        for (index, cells) in self.pdos.iter().enumerate() {
            row(cells, 335. + index as f32 * h, h, p.ink)?;
        }
        put(&self.warning, Rect::new(48., 948., 1824., 43.), 1, p.accent)?;
        put(&self.note, Rect::new(48., 995., 1824., 48.), 0, p.muted)
    }
}
