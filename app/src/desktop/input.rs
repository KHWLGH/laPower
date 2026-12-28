// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Single-line fields keep byte offsets internally. Only platform input and
//! composition APIs use UTF-16 offsets.
use super::*;
use std::collections::HashMap;
use std::ops::Range;

pub(super) type Fields = HashMap<&'static str, Entity<Field>>;

pub(super) struct Field {
    text: String,
    hint: SharedString,
    anchor: usize,
    caret: usize,
    composition: Option<Range<usize>>,
    focus: FocusHandle,
    layout: Option<(Bounds<Pixels>, ShapedLine)>,
    dragging: bool,
    invalid: bool,
    skin: Skin,
}

struct Edited;
impl EventEmitter<Edited> for Field {}

fn byte_at(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        units += c.len_utf16();
        if units > offset {
            return index;
        }
    }
    text.len()
}

fn bytes(text: &str, range: Range<usize>) -> Range<usize> {
    byte_at(text, range.start)..byte_at(text, range.end.max(range.start))
}

impl Field {
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn utf16(&self, range: Range<usize>) -> Range<usize> {
        self.text[..range.start].encode_utf16().count()
            ..self.text[..range.end].encode_utf16().count()
    }

    fn hit(&self, x: Pixels) -> usize {
        self.layout.as_ref().map_or(0, |(rect, line)| {
            line.closest_index_for_x(x - rect.left())
                .min(self.text.len())
        })
    }

    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        input: &str,
        cx: &mut Context<Self>,
    ) -> Range<usize> {
        let span = range
            .map(|r| bytes(&self.text, r))
            .or_else(|| self.composition.clone())
            .unwrap_or_else(|| self.selection());
        let available = 4096_usize.saturating_sub(self.text.len() - span.len());
        let mut clean: String = input
            .chars()
            .filter(|c| !c.is_control())
            .take(available)
            .collect();
        clean.truncate(clean.floor_char_boundary(available));
        let first = span.start;
        self.text.replace_range(span, &clean);
        self.caret = first + clean.len();
        self.anchor = self.caret;
        self.composition = None;
        self.layout = None;
        cx.emit(Edited);
        cx.notify();
        first..self.caret
    }

    fn keyboard(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if self.composition.is_some() {
            return;
        }
        let cmd = if cfg!(target_os = "macos") {
            key.modifiers.platform
        } else {
            key.modifiers.control
        };
        let selected = self.selection();
        let before = self.text[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let after = self.text[self.caret..]
            .chars()
            .next()
            .map_or(self.caret, |c| self.caret + c.len_utf8());
        let shift = key.modifiers.shift;
        match key.key.as_str() {
            "a" if cmd => {
                self.anchor = 0;
                self.caret = self.text.len();
            }
            "c" | "x" if cmd && !selected.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.text[selected].into()));
                if key.key == "x" {
                    self.replace(None, "", cx);
                }
            }
            "v" if cmd => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace(None, &text, cx);
                }
            }
            "backspace" | "delete" => {
                if selected.is_empty() {
                    self.anchor = if key.key == "delete" { after } else { before };
                }
                self.replace(None, "", cx);
            }
            "left" | "right" | "home" | "end" => {
                self.caret = match key.key.as_str() {
                    "home" => 0,
                    "end" => self.text.len(),
                    "left" if !shift && !selected.is_empty() => selected.start,
                    "right" if !shift && !selected.is_empty() => selected.end,
                    "left" => before,
                    _ => after,
                };
                if !shift {
                    self.anchor = self.caret;
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let r = bytes(&self.text, range);
        *adjusted = Some(self.utf16(r.clone()));
        Some(self.text[r].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.utf16(self.selection()),
            reversed: self.caret < self.anchor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = bytes(&self.text, range);
        self.anchor = r.start;
        self.caret = r.end;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composition.clone().map(|r| self.utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composition = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        value: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(range, value, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let span = self.replace(range, text, cx);
        if let Some(selection) = selection {
            let r = bytes(&self.text[span.clone()], selection);
            self.anchor = span.start + r.start;
            self.caret = span.start + r.end;
        }
        self.composition = (!span.is_empty()).then_some(span);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let Some((rect, line)) = &self.layout else {
            return Some(bounds);
        };
        let r = bytes(&self.text, range);
        Some(Bounds::from_corners(
            point(rect.left() + line.x_for_index(r.start), bounds.top()),
            point(rect.left() + line.x_for_index(r.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        pt: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.text[..self.hit(pt.x)].encode_utf16().count())
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let s = self.skin;
        let focus = self.focus.clone();
        let focused = focus.is_focused(window);
        let hint = self.text.is_empty();
        let text = if hint {
            self.hint.clone()
        } else {
            self.text.clone().into()
        };
        let caret = self.caret;
        let selected = self.selection();
        let mark = self.composition.clone();
        row()
            .id("edit")
            .w_full()
            .h(s.p(28.))
            .px(s.p(8.))
            .bg(s.surface)
            .overflow_hidden()
            .track_focus(&focus)
            .cursor_text()
            .border_1()
            .border_color(if self.invalid {
                s.danger
            } else if focused {
                s.hot
            } else {
                s.line
            })
            .rounded(s.p(5.))
            .on_key_down(cx.listener(Self::keyboard))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.caret = this.hit(e.position.x);
                    if !e.modifiers.shift {
                        this.anchor = this.caret;
                    }
                    this.dragging = true;
                    if e.click_count > 1 {
                        this.anchor = 0;
                        this.caret = this.text.len();
                        this.dragging = false;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.dragging && event.pressed_button == Some(MouseButton::Left) {
                    this.caret = this.hit(event.position.x);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                        let run = TextRun {
                            len: text.len(),
                            font: window.text_style().font(),
                            color: if hint { s.faint } else { s.ink },
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window
                            .text_system()
                            .shape_line(text, s.p(12.5), &[run], None);
                        let offset =
                            (line.x_for_index(caret) - bounds.size.width + px(2.)).max(px(0.));
                        let left = bounds.left() - offset;
                        let x = |idx| left + line.x_for_index(idx);
                        if focused {
                            let (a, b) = (x(selected.start), x(selected.end));
                            let color = if selected.is_empty() {
                                s.hot
                            } else {
                                s.hot.opacity(0.22)
                            };
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(a, bounds.top()),
                                    size((b - a).max(px(1.)), bounds.size.height),
                                ),
                                color,
                            ));
                            if let Some(range) = mark {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(x(range.start), bounds.bottom() - px(1.)),
                                        size(x(range.end) - x(range.start), px(1.)),
                                    ),
                                    s.hot,
                                ));
                            }
                        }
                        let rect = Bounds::new(point(left, bounds.top()), bounds.size);
                        let _ = line.paint(
                            rect.origin,
                            rect.size.height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        entity.update(cx, |this, _| this.layout = Some((rect, line)));
                    },
                )
                .w_full()
                .h(s.p(20.)),
            )
    }
}

impl Desktop {
    pub(super) fn focus_field(&self, key: &str, window: &Window, cx: &mut Context<Self>) {
        let focus = if let Some(field) = self.fields.get(key) {
            field.update(cx, |field, cx| {
                field.anchor = 0;
                field.caret = field.text.len();
                cx.notify();
                field.focus.clone()
            })
        } else if self.panel.is_some() {
            self.dialog_focus.clone()
        } else {
            self.focus.clone()
        };
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    pub(super) fn fill_field(&mut self, key: &'static str, value: String, cx: &mut Context<Self>) {
        if !self.fields.contains_key(key) {
            let _ = self.field(key, "", "", 100., cx);
        }
        self.fields[key].update(cx, |field, cx| {
            field.text = value;
            field.anchor = 0;
            field.caret = field.text.len();
            field.composition = None;
            field.layout = None;
            cx.notify();
        });
    }

    pub(super) fn field(
        &mut self,
        key: &'static str,
        value: impl Into<String>,
        hint: impl Into<SharedString>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        self.field_with_state(key, value, hint, width, false, cx)
    }

    pub(super) fn field_with_state(
        &mut self,
        key: &'static str,
        value: impl Into<String>,
        hint: impl Into<SharedString>,
        width: f32,
        invalid: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let s = self.skin;
        let hint = hint.into();
        if !self.fields.contains_key(key) {
            let text = value.into();
            let caret = text.len();
            let editor = cx.new(|cx| Field {
                text,
                hint: hint.clone(),
                anchor: caret,
                caret,
                composition: None,
                focus: cx.focus_handle().tab_stop(true),
                layout: None,
                dragging: false,
                invalid,
                skin: s,
            });
            cx.subscribe(&editor, move |this, editor, _: &Edited, cx| {
                let text = editor.read(cx).text.clone();
                match key {
                    "pdFilter" => this.filter_pd(text, cx),
                    "fontSearch" => this.filter_fonts(cx),
                    "historySearch" | "position" | "voltage" | "number" => cx.notify(),
                    "condition" | "duration" => this.sync_auto_pause_field(key, &text, cx),
                    "tempIp" | "tempPort" => this.sync_temp_field(key, &text, cx),
                    _ => {}
                }
            })
            .detach();
            self.fields.insert(key, editor);
        }
        let field = self.fields[key].clone();
        field.update(cx, |field, _| {
            field.skin = s;
            field.hint = hint;
            field.invalid = invalid;
        });
        div().flex_none().w(s.p(width)).child(field)
    }

    pub(super) fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|f| f.read(cx).text.trim().to_owned())
            .unwrap_or_default()
    }

    pub(super) fn editing(&self, window: &Window, cx: &App) -> bool {
        self.fields
            .values()
            .any(|field| field.read(cx).focus.is_focused(window))
    }

    pub(super) fn composing(&self, window: &Window, cx: &App) -> bool {
        self.fields.values().any(|field| {
            let field = field.read(cx);
            field.focus.is_focused(window) && field.composition.is_some()
        })
    }
}
