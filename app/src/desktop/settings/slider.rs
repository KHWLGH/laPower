// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy)]
pub(super) struct Slider {
    key: &'static str,
    track: Bounds<Pixels>,
    value: f64,
}

impl Slider {
    fn update(&mut self, x: Pixels) {
        let (min, max, step) = numeric_bounds(self.key);
        let fraction = f32::from(x - self.track.left()) / f32::from(self.track.size.width).max(1.);
        let steps = f64::from(fraction.clamp(0., 1.)) * (max - min) / step;
        self.value = min + steps.round() * step;
    }
}

impl Desktop {
    pub(super) fn slider_value(&self, key: &str) -> f64 {
        self.settings
            .slider
            .filter(|drag| drag.key == key)
            .map_or_else(|| self.prefs.number(key), |drag| drag.value)
    }

    pub(in crate::desktop) fn drag_slider(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(slider) = &mut self.settings.slider {
            let previous = slider.value;
            slider.update(x);
            if slider.value != previous {
                cx.notify();
            }
        }
    }

    pub(in crate::desktop) fn finish_slider(&mut self, cx: &mut Context<Self>) {
        // Rescaling the controls or decoding a blurred background during the drag
        // would move the track under the pointer or queue many expensive jobs.
        if let Some(slider) = self.settings.slider.take() {
            if slider.value != self.prefs.number(slider.key) {
                self.apply_number(slider.key, slider.value, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn slider(&self, key: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        let s = self.skin;
        let (min, max, step) = numeric_bounds(key);
        let value = self.slider_value(key);
        let progress = ((value - min) / (max - min)).clamp(0., 1.) as f32;
        let track = Rc::new(Cell::new(Bounds::default()));
        let measured = measure_bounds(track.clone());
        let dragging = self.settings.slider.is_some_and(|drag| drag.key == key);
        row()
            .id((key, 2_usize))
            .group(key)
            .relative()
            .w(s.p(if self.size.width < 620. { 116. } else { 148. }))
            .h(s.p(28.))
            .px(s.p(7.))
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .rounded(s.p(5.))
            .focus_visible(move |b| b.bg(s.tint))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let mut drag = Slider {
                        key,
                        track: track.get(),
                        value,
                    };
                    drag.update(event.position.x);
                    this.settings.slider = Some(drag);
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let next = match event.keystroke.key.as_str() {
                    "left" | "down" => (value - step).max(min),
                    "right" | "up" => (value + step).min(max),
                    "home" => min,
                    "end" => max,
                    _ => return,
                };
                this.apply_number(key, next, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(s.p(6.))
                    .child(measured)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded_full()
                            .bg(s.bg)
                            .border_1()
                            .border_color(s.line),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .w(relative(progress))
                            .rounded_full()
                            .bg(s.hot),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(progress))
                            .ml(-s.p(7.))
                            .top(-s.p(4.))
                            .size(s.p(14.))
                            .rounded_full()
                            .bg(s.raised)
                            .border_1()
                            .border_color(if dragging { s.hot } else { s.line_strong })
                            .shadow_sm()
                            .group_hover(key, move |b| b.border_color(s.hot)),
                    ),
            )
    }
}
