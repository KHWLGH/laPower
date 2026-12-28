// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Anchor popups to the rendered control, including its scroll offset and UI scale.
use super::*;
use std::{cell::Cell, rc::Rc};

pub(super) trait PopupTrigger {
    fn on_popup(
        self,
        cx: &Context<Desktop>,
        open: impl Fn(&mut Desktop, Bounds<Pixels>, &mut Context<Desktop>) + 'static,
    ) -> Self;

    fn flyout(self, panel: Panel, cx: &Context<Desktop>) -> Self
    where
        Self: Sized,
    {
        self.on_popup(cx, move |this, bounds, cx| this.open_at(panel, bounds, cx))
    }
}

impl PopupTrigger for Stateful<Div> {
    fn on_popup(
        self,
        cx: &Context<Desktop>,
        open: impl Fn(&mut Desktop, Bounds<Pixels>, &mut Context<Desktop>) + 'static,
    ) -> Self {
        // Mouse clicks only carry a point. Measure the whole control so the menu
        // stays aligned regardless of where the user clicked inside it.
        let anchor = Rc::new(Cell::new(Bounds::default()));
        let measured = anchor.clone();
        let activate = Rc::new(move |this: &mut Desktop, cx: &mut Context<Desktop>| {
            open(this, anchor.get(), cx)
        });
        let from_key = activate.clone();
        self.relative()
            .child(measure_bounds(measured))
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                // Switch between triggers in one click. A field inside the
                // current form opens a nested menu and keeps the draft.
                if event.button != MouseButton::Left {
                    return;
                }
                if let Some(menu) = &this.menu {
                    if !menu.anchor.contains(&event.position) {
                        this.close_menu(cx);
                    }
                } else if this
                    .form
                    .anchor
                    .is_some_and(|anchor| !anchor.contains(&event.position))
                    && !this.form.bounds.get().contains(&event.position)
                {
                    this.dismiss(cx);
                    this.form.focus = false;
                    this.form.return_focus = None;
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if !event.is_held && matches!(event.keystroke.key.as_str(), "up" | "down") {
                    from_key(this, cx);
                    cx.stop_propagation();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| activate(this, cx)))
    }
}

#[derive(Clone, Copy)]
pub(super) enum PopupKind {
    Menu,
    Form,
}

impl PopupKind {
    fn dismiss(self, view: &mut Desktop, cx: &mut Context<Desktop>) {
        match self {
            Self::Menu => view.close_menu(cx),
            Self::Form => view.dismiss(cx),
        }
    }
}

pub(super) fn popup(
    anchor: Bounds<Pixels>,
    view: &Desktop,
    content: impl IntoElement,
    kind: PopupKind,
    cx: &Context<Desktop>,
) -> Div {
    let s = view.skin;
    let right = anchor.center().x > s.p(view.size.width * 0.5);
    let (origin, target) = if right {
        (Anchor::TopRight, Anchor::BottomRight)
    } else {
        (Anchor::TopLeft, Anchor::BottomLeft)
    };
    // Occlude the background of a form even when one of its fields has a
    // menu open. Only the frontmost layer may dismiss on an outside click.
    let form = matches!(kind, PopupKind::Form);
    let top = !form || view.menu.is_none();
    let outside = div()
        .absolute()
        .size_full()
        .when(!top, |b| b.occlude())
        .when(top, |b| {
            b.capture_any_mouse_down(cx.listener(move |this, _, window, cx| {
                if (form && this.form.anchor.is_some()) || this.menu.is_some() {
                    kind.dismiss(this, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_scroll(cx.listener(move |this, _, _, cx| {
                kind.dismiss(this, cx);
                cx.stop_propagation();
            }))
        });
    div().absolute().size_full().child(outside).child(
        anchored()
            .anchor(origin)
            .attach(anchor, target)
            .offset(point(px(0.), s.p(3.)))
            .snap_to_window_with_margin(s.p(8.))
            .child(content),
    )
}

/// Unified lightweight anchored popover shell sharing the same visual grammar
/// as [`Dropdown`] (no window titlebar, no `×` button, no modal footer).
pub(super) fn popover_frame(
    id: usize,
    width: f32,
    compact_pad: bool,
    anchor: Bounds<Pixels>,
    body: impl IntoElement,
    view: &Desktop,
    cx: &Context<Desktop>,
) -> Div {
    let s = view.skin;
    let pad = s.p(if compact_pad { 6. } else { 10. });
    let frame = col()
        .id(("panel", id))
        .tab_group()
        .track_focus(&view.dialog_focus)
        .w(s.p(width.min(view.size.width - 20.)))
        .max_h(view.popup_height(anchor))
        .bg(s.raised)
        .border_1()
        .border_color(s.line_strong)
        .rounded(s.p(6.))
        .shadow_md()
        .occlude()
        .child(measure_bounds(view.form.bounds.clone()))
        .child(
            div()
                .id(("dialog-content", id))
                .overflow_y_scroll()
                .track_scroll(&view.form.scroll)
                .min_h_0()
                .p(pad)
                .child(body),
        )
        .child(s.scrollbar(&view.form.scroll, cx));
    popup(anchor, view, frame, PopupKind::Form, cx)
}

pub(super) struct OptionRow {
    pub label: String,
    pub detail: String,
    pub icon: &'static str,
    pub enabled: bool,
    pub swatch: Option<Hsla>,
}

impl From<String> for OptionRow {
    fn from(label: String) -> Self {
        Self {
            label,
            detail: String::new(),
            icon: "",
            enabled: true,
            swatch: None,
        }
    }
}

impl From<Hsla> for OptionRow {
    fn from(color: Hsla) -> Self {
        Self {
            swatch: Some(color),
            ..color_hex(color).into()
        }
    }
}

const SWATCH_COLUMNS: usize = 8;

type Pick = Box<dyn FnOnce(&mut Desktop, usize, &mut Context<Desktop>)>;

pub(super) struct Dropdown {
    pub id: &'static str,
    anchor: Bounds<Pixels>,
    rows: Vec<OptionRow>,
    selected: Option<usize>,
    cursor: usize,
    scroll: ScrollHandle,
    pick: Pick,
}

impl Desktop {
    pub(super) fn popup_height(&self, anchor: Bounds<Pixels>) -> Pixels {
        let s = self.skin;
        anchor.top().max(s.p(self.size.height) - anchor.bottom()) - s.p(15.)
    }

    pub(super) fn close_popups(&mut self, cx: &mut Context<Self>) {
        self.finish_gesture(cx);
        self.pd.resize_start = None;
        self.finish_slider(cx);
        if self.scroll_drag.take().is_some() {
            cx.notify();
        }
        self.close_menu(cx);
        if self.form.anchor.is_some() {
            self.dismiss(cx);
        }
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn select_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        available: bool,
    ) -> Stateful<Div> {
        let s = self.skin;
        let expanded = self.menu.as_ref().is_some_and(|menu| menu.id == id)
            || self.panel == Some(Panel::Font(id));
        s.button(id, "", "", enabled(available, Kind::Plain))
            .justify_between()
            .px(s.p(8.))
            .gap(s.p(8.))
            .min_w_0()
            .when(expanded, |b| b.border_color(s.hot))
            .child(div().min_w_0().truncate().child(label.into()))
            .child(s.chevron(expanded))
    }

    pub(super) fn show_menu(
        &mut self,
        id: &'static str,
        anchor: Bounds<Pixels>,
        rows: impl IntoIterator<Item = impl Into<OptionRow>>,
        selected: Option<usize>,
        cx: &mut Context<Self>,
        pick: impl FnOnce(&mut Self, usize, &mut Context<Self>) + 'static,
    ) {
        let rows: Vec<_> = rows.into_iter().map(Into::into).collect();
        let Some(first) = rows.iter().position(|row| row.enabled) else {
            return;
        };
        let cursor = selected
            .filter(|&i| rows.get(i).is_some_and(|r| r.enabled))
            .unwrap_or(first);
        let scroll = ScrollHandle::default();
        scroll.scroll_to_item(cursor);
        self.chart.cursor = None;
        self.menu = Some(Dropdown {
            id,
            anchor,
            rows,
            selected,
            cursor,
            scroll,
            pick: Box::new(pick),
        });
        cx.notify();
    }

    fn pick_option(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else { return };
        if menu.rows.get(index).is_some_and(|item| item.enabled) {
            (menu.pick)(self, index, cx);
        }
        cx.notify();
    }

    pub(super) fn menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.menu else { return };
        let cursor = menu.cursor;
        let grid = menu.rows[0].swatch.is_some();
        let next = match key {
            "escape" | "tab" => return self.close_menu(cx),
            "enter" | "space" => return self.pick_option(cursor, cx),
            "up" if grid => cursor.checked_sub(SWATCH_COLUMNS),
            "down" if grid => {
                (cursor + SWATCH_COLUMNS < menu.rows.len()).then_some(cursor + SWATCH_COLUMNS)
            }
            "left" if grid => cursor.checked_sub(1),
            "right" if grid => (cursor + 1 < menu.rows.len()).then_some(cursor + 1),
            "up" => (0..cursor).rev().find(|&i| menu.rows[i].enabled),
            "down" => (cursor + 1..menu.rows.len()).find(|&i| menu.rows[i].enabled),
            "home" => menu.rows.iter().position(|row| row.enabled),
            "end" => menu.rows.iter().rposition(|row| row.enabled),
            _ => None,
        };
        if let Some(next) = next {
            menu.cursor = next;
            menu.scroll.scroll_to_item(next);
            cx.notify();
        }
    }
}

impl Dropdown {
    fn option(
        &self,
        index: usize,
        item: &OptionRow,
        view: &Desktop,
        cx: &Context<Desktop>,
    ) -> Stateful<Div> {
        let s = view.skin;
        let current = self.selected == Some(index);
        let option = row()
            .id(("option", index))
            .flex_none()
            .rounded(s.p(5.))
            .when(item.enabled, |b| {
                b.cursor_pointer()
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if let Some(menu) = &mut this.menu {
                            if *hovered && menu.cursor != index {
                                menu.cursor = index;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_option(index, cx)))
            });
        if let Some(color) = item.swatch {
            return option
                .size(s.p(28.))
                .justify_center()
                .border_1()
                .border_color(if index == self.cursor {
                    s.hot
                } else {
                    transparent_black()
                })
                .tooltip(shell::tip(item.label.clone()))
                .child(
                    row()
                        .size(s.p(20.))
                        .rounded(s.p(4.))
                        .justify_center()
                        .bg(color)
                        .border_1()
                        .border_color(s.ink.opacity(0.14))
                        .when(current, |b| {
                            b.child(
                                div()
                                    .size(s.p(8.))
                                    .rounded_full()
                                    .bg(white())
                                    .border_1()
                                    .border_color(black().opacity(0.45)),
                            )
                        }),
                );
        }
        let fg = if !item.enabled { s.faint } else { s.ink };
        option
            .gap(s.p(8.))
            .h(s.p(28.))
            .px(s.p(8.))
            .text_size(s.p(12.5))
            .text_color(fg)
            .when(current, |b| b.font_weight(FontWeight::MEDIUM))
            .when(item.label.len() > 28, |row| {
                row.tooltip(shell::tip(item.label.clone()))
            })
            .when(index == self.cursor, |b| b.bg(s.hover))
            .when(!item.icon.is_empty(), |b| {
                b.child(s.icon(item.icon, 14.).text_color(if item.enabled {
                    s.muted
                } else {
                    s.faint
                }))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(item.label.clone()),
            )
            .when(!item.detail.is_empty(), |b| {
                b.child(
                    s.label(item.detail.clone())
                        .font_family(view.mono())
                        .font_features(tabular_features())
                        .flex_none(),
                )
            })
            .child(
                div()
                    .w(s.p(14.))
                    .flex_none()
                    .text_color(s.hot)
                    .when(current, |b| b.child("✓")),
            )
    }

    pub(super) fn render(&self, view: &Desktop, cx: &Context<Desktop>) -> Div {
        let s = view.skin;
        let grid = self.rows[0].swatch.is_some();
        let width = match self.id {
            _ if grid => 28. * SWATCH_COLUMNS as f32 + 12.,
            "rate" => 284.,
            "device-menu" => 316.,
            "emulation" | "language" => 256.,
            "legalDocument" => 352.,
            _ => 188.,
        };
        let width = s
            .p(width)
            .max(self.anchor.size.width)
            .min(s.p(view.size.width - 20.));
        let height = view.popup_height(self.anchor).min(s.p(400.));
        let list = col()
            .when(grid, |b| b.flex_row().flex_wrap().justify_center())
            .id(format!("choices-{}", self.id))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .min_h_0()
            .children(
                self.rows
                    .iter()
                    .enumerate()
                    .map(|(index, item)| self.option(index, item, view, cx)),
            );
        let frame = col()
            .occlude()
            .w(width)
            .max_h(height)
            .capture_any_mouse_down(|_, window, _| window.prevent_default())
            .p(s.p(4.))
            .bg(s.raised)
            .border_1()
            .border_color(s.line_strong)
            .rounded(s.p(6.))
            .shadow_md()
            .child(list)
            .child(s.scrollbar(&self.scroll, cx));
        popup(self.anchor, view, frame, PopupKind::Menu, cx)
    }
}
