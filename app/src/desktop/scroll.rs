// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Overlay scrollbars share GPUI's offset with wheel and keyboard navigation.
use super::*;
use std::{cell::Cell, rc::Rc};

pub(super) trait ScrollIntoView:
    InteractiveElement + ParentElement + Styled + Sized
{
    /// Tab moves focus on key-down. Its release reaches the new control,
    /// including a nested field which may be outside its scroll viewport.
    fn reveal_on_tab(self, scroll: &ScrollHandle) -> Self {
        let scroll = scroll.clone();
        let bounds = Rc::new(Cell::new(Bounds::default()));
        self.relative()
            .child(measure_bounds(bounds.clone()))
            .on_key_up(move |event, window, _| {
                if event.keystroke.key != "tab" {
                    return;
                }
                let viewport = scroll.bounds();
                let item = bounds.get();
                let space = (viewport.size.height - item.size.height).max(px(0.));
                let margin = (space * 0.5).min(window.rem_size() * 0.375);
                let top = viewport.top() + margin - item.top();
                let bottom = viewport.bottom() - margin - item.bottom();
                let delta = top.max(px(0.)) + bottom.min(px(0.));
                let offset = scroll.offset();
                let target = (offset.y + delta).clamp(-scroll.max_offset().y, px(0.));
                if target != offset.y {
                    scroll.set_offset(point(offset.x, target));
                    window.refresh();
                }
            })
    }
}

impl ScrollIntoView for Div {}
impl ScrollIntoView for Stateful<Div> {}

enum DragTarget {
    Handle(ScrollHandle),
    List(ListState),
}

pub(super) struct ScrollDrag {
    target: DragTarget,
    horizontal: bool,
    origin: Pixels,
    travel: Pixels,
}

impl Drop for ScrollDrag {
    fn drop(&mut self) {
        if let DragTarget::List(list) = &self.target {
            list.scrollbar_drag_ended();
        }
    }
}

pub(super) fn shift_scroll_x(
    handle: &ScrollHandle,
    event: &ScrollEvent,
    window: &Window,
    cx: &mut Context<Desktop>,
) {
    if !event.modifiers.shift {
        return;
    }
    let delta = event.delta.pixel_delta(window.line_height());
    let dx = if !delta.x.is_zero() { delta.x } else { delta.y };
    let max_x = handle.max_offset().x;
    if max_x <= px(0.) || dx.is_zero() {
        return;
    }
    let offset = handle.offset();
    let next_x = (offset.x + dx).clamp(-max_x, px(0.));
    if next_x != offset.x {
        handle.set_offset(point(next_x, offset.y));
        cx.notify();
    }
    cx.stop_propagation();
}

impl Desktop {
    fn scroll_to_pointer(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &self.scroll_drag else {
            return;
        };
        let coord = if drag.horizontal {
            position.x
        } else {
            position.y
        };
        let fraction = ((coord - drag.origin) / drag.travel).clamp(0., 1.);
        match &drag.target {
            DragTarget::Handle(handle) => {
                let offset = handle.offset();
                if drag.horizontal {
                    handle.set_offset(point(-handle.max_offset().x * fraction, offset.y));
                } else {
                    handle.set_offset(point(offset.x, -handle.max_offset().y * fraction));
                    if self.page == Page::Settings && self.panel.is_none() && self.menu.is_none() {
                        self.sync_settings_nav();
                    }
                }
            }
            DragTarget::List(list) => {
                let max = list.max_offset_for_scrollbar().y;
                list.set_offset_from_scrollbar(point(px(0.), -max * fraction));
            }
        }
        cx.notify();
    }

    pub(super) fn scroll_overlay(&self, cx: &Context<Self>) -> Div {
        div()
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.scroll_to_pointer(event.position, cx);
                } else {
                    this.scroll_drag = None;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    this.scroll_to_pointer(event.position, cx);
                    this.scroll_drag = None;
                }),
            )
    }
}

impl Skin {
    // Render as a sibling after the viewport. Track bounds are only available
    // after GPUI has laid out the content and clamped its scroll offset.
    pub(super) fn scrollbar(
        self,
        handle: &ScrollHandle,
        cx: &Context<Desktop>,
    ) -> impl IntoElement {
        let handle = handle.clone();
        let view = cx.weak_entity();
        canvas(
            move |canvas_bounds, window, _| {
                let bounds = handle.bounds();
                let max = handle.max_offset().y;
                let width = self.p(9.);
                let height = bounds.size.height - self.p(8.);
                if max <= self.p(1.) || height <= self.p(12.) {
                    return None;
                }
                let length = (height * (bounds.size.height / (bounds.size.height + max)))
                    .max(self.p(22.))
                    .min(height * 0.8);
                let travel = height - length;
                let right = bounds.right().min(canvas_bounds.right());
                let track = Bounds::new(
                    point(right - width, bounds.top() + self.p(4.)),
                    size(width, height),
                );
                let top = track.top() - travel * (handle.offset().y / max);
                let hitbox = window.insert_hitbox(track, HitboxBehavior::BlockMouseExceptScroll);
                Some((handle, hitbox, top, length, travel))
            },
            move |_, state, window, _| {
                let Some((handle, hitbox, top, length, travel)) = state else {
                    return;
                };
                let hovered = hitbox.is_hovered(window);
                let width = self.p(if hovered { 6. } else { 4. });
                let thumb = Bounds::new(
                    point(hitbox.bounds.center().x - width * 0.5, top),
                    size(width, length),
                );
                let color = if hovered {
                    self.muted.opacity(0.75)
                } else {
                    self.faint.opacity(0.38)
                };
                window.paint_quad(fill(thumb, color).corner_radii(width * 0.5));
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    let y = event.position.y;
                    let grab = if (top..=top + length).contains(&y) {
                        y - top
                    } else {
                        length * 0.5
                    };
                    let _ = view.update(cx, |this, cx| {
                        this.scroll_drag = Some(ScrollDrag {
                            target: DragTarget::Handle(handle.clone()),
                            horizontal: false,
                            origin: hitbox.bounds.top() + grab,
                            travel,
                        });
                        this.scroll_to_pointer(event.position, cx);
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .size_full()
    }

    pub(super) fn list_scrollbar(
        self,
        list: &ListState,
        cx: &Context<Desktop>,
    ) -> impl IntoElement {
        let list = list.clone();
        let view = cx.weak_entity();
        canvas(
            move |canvas_bounds, window, _| {
                let bounds = list.viewport_bounds();
                let max = list.max_offset_for_scrollbar().y;
                let width = self.p(9.);
                let height = bounds.size.height - self.p(8.);
                if max <= self.p(1.) || height <= self.p(12.) {
                    return None;
                }
                let length = (height * (bounds.size.height / (bounds.size.height + max)))
                    .max(self.p(22.))
                    .min(height * 0.8);
                let travel = height - length;
                let right = bounds.right().min(canvas_bounds.right());
                let track = Bounds::new(
                    point(right - width, bounds.top() + self.p(4.)),
                    size(width, height),
                );
                let offset_y = list.scroll_px_offset_for_scrollbar().y;
                let top = track.top() - travel * (offset_y / max).clamp(-1., 0.);
                let hitbox = window.insert_hitbox(track, HitboxBehavior::BlockMouseExceptScroll);
                Some((list, hitbox, top, length, travel))
            },
            move |_, state, window, _| {
                let Some((list, hitbox, top, length, travel)) = state else {
                    return;
                };
                let hovered = hitbox.is_hovered(window);
                let width = self.p(if hovered { 6. } else { 4. });
                let thumb = Bounds::new(
                    point(hitbox.bounds.center().x - width * 0.5, top),
                    size(width, length),
                );
                let color = if hovered {
                    self.muted.opacity(0.75)
                } else {
                    self.faint.opacity(0.38)
                };
                window.paint_quad(fill(thumb, color).corner_radii(width * 0.5));
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    let y = event.position.y;
                    let grab = if (top..=top + length).contains(&y) {
                        y - top
                    } else {
                        length * 0.5
                    };
                    let _ = view.update(cx, |this, cx| {
                        list.scrollbar_drag_started();
                        this.scroll_drag = Some(ScrollDrag {
                            target: DragTarget::List(list.clone()),
                            horizontal: false,
                            origin: hitbox.bounds.top() + grab,
                            travel,
                        });
                        this.scroll_to_pointer(event.position, cx);
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .size_full()
    }

    pub(super) fn h_scrollbar(
        self,
        handle: &ScrollHandle,
        cx: &Context<Desktop>,
    ) -> impl IntoElement {
        let handle = handle.clone();
        let view = cx.weak_entity();
        canvas(
            move |canvas_bounds, window, _| {
                let bounds = handle.bounds();
                let max = handle.max_offset().x;
                let height = self.p(9.);
                let width = bounds.size.width - self.p(16.);
                if max <= self.p(1.) || width <= self.p(12.) {
                    return None;
                }
                let length = (width * (bounds.size.width / (bounds.size.width + max)))
                    .max(self.p(24.))
                    .min(width * 0.85);
                let travel = width - length;
                let bottom = bounds.bottom().min(canvas_bounds.bottom());
                let track = Bounds::new(
                    point(bounds.left() + self.p(4.), bottom - height),
                    size(width, height),
                );
                let left = track.left() - travel * (handle.offset().x / max);
                let hitbox = window.insert_hitbox(track, HitboxBehavior::BlockMouseExceptScroll);
                Some((handle, hitbox, left, length, travel))
            },
            move |_, state, window, _| {
                let Some((handle, hitbox, left, length, travel)) = state else {
                    return;
                };
                let hovered = hitbox.is_hovered(window);
                let height = self.p(if hovered { 6. } else { 4. });
                let thumb = Bounds::new(
                    point(left, hitbox.bounds.center().y - height * 0.5),
                    size(length, height),
                );
                let color = if hovered {
                    self.muted.opacity(0.75)
                } else {
                    self.faint.opacity(0.45)
                };
                window.paint_quad(fill(thumb, color).corner_radii(height * 0.5));
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || event.button != MouseButton::Left
                        || !hitbox.is_hovered(window)
                    {
                        return;
                    }
                    let x = event.position.x;
                    let grab = if (left..=left + length).contains(&x) {
                        x - left
                    } else {
                        length * 0.5
                    };
                    let _ = view.update(cx, |this, cx| {
                        this.scroll_drag = Some(ScrollDrag {
                            target: DragTarget::Handle(handle.clone()),
                            horizontal: true,
                            origin: hitbox.bounds.left() + grab,
                            travel,
                        });
                        this.scroll_to_pointer(event.position, cx);
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .size_full()
    }
}
