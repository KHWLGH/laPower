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

fn push_wrapped_token(
    lines: &mut Vec<String>,
    line: &mut String,
    token: &str,
    max_width: f32,
    measure: &impl Fn(&str) -> f32,
) {
    for word in token.split(' ') {
        if word.is_empty() {
            continue;
        }
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if measure(&candidate) <= max_width {
            *line = candidate;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(line));
        }
        if measure(word) <= max_width {
            *line = word.to_owned();
        } else {
            for ch in word.chars() {
                let mut next = line.clone();
                next.push(ch);
                if measure(&next) > max_width && !line.is_empty() {
                    lines.push(std::mem::take(line));
                }
                line.push(ch);
            }
        }
    }
}

fn wrap_detail(detail: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    if detail.is_empty() {
        return vec![String::new()];
    }
    let mut lines = Vec::new();
    let mut line = String::new();
    for chunk in detail.split("  ·  ") {
        for part in chunk.split(" · ") {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let candidate = if line.is_empty() {
                part.to_owned()
            } else {
                format!("{line} · {part}")
            };
            if measure(&candidate) <= max_width {
                line = candidate;
            } else {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                if measure(part) <= max_width {
                    line = part.to_owned();
                } else {
                    push_wrapped_token(&mut lines, &mut line, part, max_width, &measure);
                }
            }
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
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
        result?;
        super::commit(staged, path)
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
            let lines = wrap_detail(detail, 520., |s| canvas.text_width(s, 0));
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockPainter {
        drawn: RefCell<Vec<(String, Rect)>>,
    }

    impl MockPainter {
        fn new() -> Self {
            Self {
                drawn: RefCell::new(Vec::new()),
            }
        }
    }

    impl Painter for MockPainter {
        fn clear(&self, _: Color) {}
        fn app_icon(&self, _: Rect) {}
        fn text(&self, value: &str, bounds: Rect, _: usize, _: Color, _: Align) {
            self.drawn.borrow_mut().push((value.to_owned(), bounds));
        }
        fn text_width(&self, value: &str, _: usize) -> f32 {
            value.chars().count() as f32 * 10.
        }
        fn line(&self, _: f32, _: f32, _: f32, _: f32, _: Color, _: f32) {}
        fn rounded(&self, _: Rect, _: Color, _: f32) {}
        fn fill(&self, _: Rect, _: Color) {}
        fn dot(&self, _: f32, _: f32, _: f32, _: Color) {}
        fn clip(&self, _: Rect) {}
        fn unclip(&self) {}
        fn opacity(&self, _: f32) {}
    }

    fn test_palette() -> Palette {
        let colors = VideoPalette {
            background: "#ffffff".into(),
            card: "#fafafa".into(),
            ink: "#242424".into(),
            muted: "#424242".into(),
            border: "#e0e0e0".into(),
            accent: "#f7630c".into(),
            soft: "#f0f0f0".into(),
            energy: "#00cc6a".into(),
            series: [
                "#3a96dd".into(),
                "#00cc6a".into(),
                "#f7630c".into(),
                "#d13438".into(),
            ],
        };
        Palette::new(&colors).unwrap()
    }

    fn base_sheet(results: Vec<(String, String, String, bool)>) -> Sheet {
        Sheet {
            title: "laPower   /   Protocol detection report".into(),
            metadata: "POWER-Z KM003C · 2026-01-01 00:00:00".into(),
            status: "Detection complete".into(),
            context: "FW 1.9.9   ·   PDM 2.0   ·   12.3 s".into(),
            results,
            pdo_title: "Complete PD capabilities".into(),
            pdo_scope: "Independently read during this detection".into(),
            columns: [
                "#".into(),
                "Type".into(),
                "Voltage".into(),
                "Current".into(),
                "Power".into(),
            ],
            pdos: vec![[
                "1".into(),
                "Fixed".into(),
                "5 V".into(),
                "3.00 A".into(),
                "15.00 W".into(),
            ]],
            empty: "No PDOs".into(),
            warning: String::new(),
            note: "Reference note".into(),
            overflow: "protocolReportOverflow".into(),
        }
    }

    #[test]
    fn multi_voltage_epr_and_long_details_wrap_inside_520px_column() {
        let pd_detail = "At least PD 3.1 (EPR PDO) · 5 V · 9 V · 12 V · 15 V · 20 V · 28 V · PPS 3.3–21 V · EPR AVS 15–28 V";
        let legacy_detail = "PD 3.1  ·  5 V · 9 V · 12 V · 15 V · 20 V · 28 V · PPS 3.3–21 V";
        let long_cjk = "测试超长不可按空格分割的协议版本与冲突说明信息字段超过五百二十像素宽度时应安全折行显示";
        let mut results = vec![
            ("USB PD".into(), "Supported".into(), pd_detail.into(), true),
            (
                "UFCS".into(),
                "Supported".into(),
                legacy_detail.into(),
                true,
            ),
            ("PPS".into(), "Supported".into(), long_cjk.into(), true),
        ];
        for i in 0..10 {
            results.push((
                format!("Proto {i}"),
                "Not supported".into(),
                String::new(),
                false,
            ));
        }
        let sheet = base_sheet(results);
        let painter = MockPainter::new();
        sheet.draw(&painter, test_palette()).unwrap();

        let detail_lines: Vec<String> = painter
            .drawn
            .borrow()
            .iter()
            .filter(|(_, rect)| (rect.x - 378.).abs() < 0.1)
            .map(|(text, rect)| {
                assert!(painter.text_width(text, 0) <= rect.w);
                text.clone()
            })
            .collect();
        let joined = detail_lines.join(" ");
        assert!(joined.contains("EPR AVS 15–28 V"));
        assert!(joined.contains("PPS 3.3–21 V"));
        assert!(joined.contains("安全折行显示"));
    }

    #[test]
    fn genuine_vertical_overflow_still_returns_overflow_error() {
        let results = (0..25)
            .map(|i| {
                (
                    format!("P{i}"),
                    "Supported".into(),
                    "5 V · 9 V".into(),
                    true,
                )
            })
            .collect();
        let sheet = base_sheet(results);
        let painter = MockPainter::new();
        assert_eq!(
            sheet.draw(&painter, test_palette()).unwrap_err(),
            "protocolReportOverflow"
        );
    }
}
