// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Exercise the production GPUI view, event listeners, layout and chart upload.
//! The fixture, gesture cadence and scenario names match the measurements
//! documented in docs/PERFORMANCE.md. Enabled only by the bench-window feature.
use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Instant;

#[derive(Default, Clone, Copy)]
struct Stages {
    raster: f64,
    upload: f64,
}

thread_local! {
    static STAGES: std::cell::Cell<Stages> = std::cell::Cell::default();
}

pub(super) fn finish_texture(raster: Duration, ready: Instant) {
    let mut value = STAGES.get();
    // Raster work may overlap layout. Time it on the worker that performed it.
    value.raster += ms(raster);
    value.upload += ms(ready.elapsed());
    STAGES.set(value);
}

fn recording(n: usize, append: bool) -> Recording {
    let mut recording = Recording::default();
    for j in 0..n {
        let values = std::array::from_fn(|i| {
            let wave = 0.55 * (j as f64 * (0.71 + i as f64 * 0.05)).sin()
                + 0.35 * (j as f64 / (980. + 30. * i as f64)).sin();
            let base = if i == 1 {
                -3.
            } else if i < 4 {
                8. + i as f64
            } else {
                1.5 + i as f64 * 0.55
            };
            base + wave
        });
        recording.push(crate::recording::Point {
            x: j as f64 / 1000.,
            wall_ms: if append {
                1_700_000_000_000. + j as f64
            } else {
                f64::NAN
            },
            values,
            segment: if append { 1. } else { f64::NAN },
            magnitude: f64::NAN,
            interval_ms: 1.,
        });
    }
    recording
}

#[derive(Default)]
struct Meter {
    requested: Option<Instant>,
    previous: Option<(f64, f64)>,
    last: Option<Instant>,
    input: Vec<f64>,
    draw: Vec<f64>,
    gaps: Vec<f64>,
    windows: Vec<(f64, f64)>,
    raster: Vec<f64>,
    upload: Vec<f64>,
}

fn ms(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.
}

fn p95(samples: &[f64]) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(95 * sorted.len()).div_ceil(100) - 1]
}

impl Meter {
    fn finish(&mut self, range: (f64, f64), start: Instant) {
        let Some(requested) = self.requested else {
            return;
        };
        if self.previous == Some(range) {
            return;
        }
        self.requested = None;
        self.previous = Some(range);
        self.windows.push(range);
        let now = Instant::now();
        if let Some(last) = self.last.replace(now) {
            self.gaps.push(ms(now - last));
        }
        self.input.push(ms(now - requested));
        self.draw.push(ms(now - start));
        let stages = STAGES.get();
        self.raster.push(stages.raster);
        self.upload.push(stages.upload);
    }
}

struct Driver {
    desktop: Entity<Desktop>,
    meter: Rc<RefCell<Meter>>,
}

impl Render for Driver {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = Instant::now();
        STAGES.set(Stages::default());
        let meter = self.meter.clone();
        let view = self.desktop.read(cx);
        let range = view.chart.range(&view.data);
        // This canvas is painted after the entire desktop. End the sample before
        // GPU presentation, matching the browser's end-of-draw hook.
        div()
            .relative()
            .size_full()
            .child(self.desktop.clone())
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, _, _| meter.borrow_mut().finish(range, start),
                )
                .absolute()
                .size_full(),
            )
    }
}

type Handle = WindowHandle<Driver>;

fn dispatch(handle: Handle, input: PlatformInput, cx: &mut AsyncApp) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.dispatch_event(input, cx);
    })
    .unwrap();
}

// Replay through the production adapter and consumer while the UI is busy.
// State and output live in the benchmark's isolated profile.
struct Incoming {
    stop: Arc<AtomicBool>,
    worker: Task<usize>,
}

impl Incoming {
    fn start(handle: Handle, cx: &mut AsyncApp) -> Self {
        let (feed, first, segment) = handle
            .update(cx, |driver, _, cx| {
                driver.desktop.update(cx, |view, _| {
                    let feed = view.feed.clone();
                    let mut state = feed.capture.lock().unwrap();
                    *state = Default::default();
                    state.generation = 1;
                    state.data = view.data.clone();
                    state.set_limits(crate::events::Limits {
                        signed: true,
                        device_temp: true,
                        limit_mb: 8192,
                        auto_pause: None,
                    });
                    let segment = state.begin();
                    (feed.clone(), state.data.len(), segment)
                })
            })
            .unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let worker = cx.background_spawn(async move {
            let ack = AtomicU64::new(0);
            let clock = Instant::now();
            let mut count = 0;
            let mut samples = Vec::with_capacity(20);
            while !stopping.load(Ordering::Acquire) {
                std::thread::sleep(
                    Duration::from_millis(count + 20).saturating_sub(clock.elapsed()),
                );
                if stopping.load(Ordering::Acquire) {
                    break;
                }
                samples.clear();
                for seq in count + 1..=count + 20 {
                    let wave = (((first as u64 + seq - 1) as f64) * 0.73).sin() as f32;
                    let mut sample = crate::stream::sample_at(seq * 1000, -3. + wave);
                    sample.wall_anchor_ms += first as u64 - 1;
                    sample.seq = seq;
                    sample.segment = segment;
                    sample.rate_ms = 1;
                    sample.data.voltage = 8. + wave;
                    sample.data.power = 10. + wave;
                    sample.data.temperature = Some(11. + wave);
                    sample.data.dp = Some(2. + wave);
                    sample.data.dn = Some(2.5 + wave);
                    sample.data.cc1 = 3. + wave;
                    sample.data.cc2 = 3.5 + wave;
                    samples.push(sample);
                }
                feed.consume(&samples, &[], None, &ack).unwrap();
                count += 20;
                assert_eq!(ack.load(Ordering::Acquire), count);
            }
            count as usize
        });
        Self { stop, worker }
    }

    async fn finish(self, handle: Handle, cx: &mut AsyncApp) -> usize {
        self.stop.store(true, Ordering::Release);
        let count = self.worker.await;
        handle
            .update(cx, |driver, _, cx| {
                driver.desktop.update(cx, |view, cx| {
                    view.feed.capture.lock().unwrap().pause();
                    view.refresh_snapshot(cx);
                })
            })
            .unwrap();
        count
    }
}

async fn measure(
    handle: Handle,
    cx: &mut AsyncApp,
    n: usize,
    ratio: f32,
    scenario: &str,
    run: usize,
    append: bool,
) -> Value {
    let navigate = scenario == "navigator";
    let rapid = scenario == "rapid-synthetic-wheel";
    let steps = if rapid { 96 } else { 40 };
    let interval_ms = if rapid { 1000. / 120. } else { 22. };
    let meter = handle
        .update(cx, |driver, _, cx| {
            driver.desktop.update(cx, |view, cx| {
                view.recording = scenario == "recording-wheel";
                view.chart.reset_view();
                if !navigate {
                    let end = view.data.last_x();
                    let span = if rapid {
                        20. / end
                    } else {
                        (20_000_000. / n as f64).ceil() / 1000.
                    };
                    view.chart
                        .select(&view.data, 0.25 * end, (0.25 + span) * end);
                }
                cx.notify();
            });
            driver.meter.clone()
        })
        .unwrap();
    cx.background_executor()
        .timer(Duration::from_millis(250))
        .await;
    let (main, slider, initial, scale, points) = handle
        .update(cx, |driver, _, cx| {
            let view = driver.desktop.read(cx);
            assert!(view.data.len() >= n);
            assert!(view.page == Page::Monitor && view.panel.is_none());
            assert_eq!(view.prefs.channels(), [true; 8]);
            assert!(
                (view.size.width - 1520.).abs() <= 2. && (view.size.height - 920.).abs() <= 2.,
                "unexpected benchmark viewport: {:?}",
                view.size
            );
            (
                view.chart.plot.get(),
                view.chart.overview.get(),
                view.chart.range(&view.data),
                view.skin.scale,
                view.data.len(),
            )
        })
        .unwrap();
    assert!(main.size.width > px(0.) && slider.size.width > px(0.));
    let mut cursor = point(slider.right() - px(4. * scale), slider.center().y);
    if navigate {
        dispatch(
            handle,
            PlatformInput::MouseDown(MouseDownEvent {
                position: cursor,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    }
    *meter.borrow_mut() = Meter {
        previous: Some(initial),
        ..Default::default()
    };
    let incoming = (append && scenario == "recording-wheel").then(|| Incoming::start(handle, cx));
    let mut dispatch_lag = Vec::with_capacity(steps);
    let started = Instant::now();
    for i in 0..steps {
        let event = if navigate {
            let x = 0.08 + 0.88 * (1. - i as f32 / (steps - 1) as f32);
            cursor.x = slider.left() + slider.size.width * x;
            PlatformInput::MouseMove(MouseMoveEvent {
                position: cursor,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            })
        } else {
            let amount = if rapid { 18. } else { 90. };
            PlatformInput::Scroll(ScrollEvent {
                position: point(main.left() + main.size.width * 0.47, main.center().y),
                delta: ScrollDelta::Pixels(point(
                    px(0.),
                    px(if i < steps / 2 { amount } else { -amount }),
                )),
                ..Default::default()
            })
        };
        dispatch_lag.push(ms(started.elapsed()) - i as f64 * interval_ms);
        meter
            .borrow_mut()
            .requested
            .get_or_insert_with(Instant::now);
        dispatch(handle, event, cx);
        let due = Duration::from_secs_f64((i + 1) as f64 * interval_ms / 1000.);
        cx.background_executor()
            .timer(due.saturating_sub(started.elapsed()))
            .await;
    }
    if navigate {
        dispatch(
            handle,
            PlatformInput::MouseUp(MouseUpEvent {
                position: cursor,
                button: MouseButton::Left,
                ..Default::default()
            }),
            cx,
        );
    }
    cx.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    let appended = if let Some(incoming) = incoming {
        let count = incoming.finish(handle, cx).await;
        assert!(count > 500);
        count
    } else {
        0
    };
    let final_range = handle
        .update(cx, |driver, _, cx| {
            let view = driver.desktop.read(cx);
            assert_eq!(view.data.len(), points + appended);
            assert!(
                view.chart.frozen.is_none(),
                "axes still frozen after release"
            );
            view.chart.range(&view.data)
        })
        .unwrap();
    if navigate {
        let end = 0.08 + 4. * f64::from(scale) / f64::from(f32::from(slider.size.width));
        assert!(
            (final_range.1 / initial.1 - end).abs() < 0.001,
            "navigator lost grab offset"
        );
    } else {
        assert!(
            (final_range.0 - initial.0).abs() < 1e-8 && (final_range.1 - initial.1).abs() < 1e-8
        );
    }
    let m = meter.borrow();
    assert!(m.input.len() > 4, "too few frames for {scenario}");
    assert_eq!(m.previous, Some(final_range));
    if rapid {
        let anchor = initial.0 + 0.47 * (initial.1 - initial.0);
        assert!(m
            .windows
            .iter()
            .all(|(a, b)| (a + 0.47 * (b - a) - anchor).abs() < 0.05));
        assert!(
            m.input.len() > steps / 2 && m.input.len() <= steps,
            "{} of {steps} rapid windows",
            m.input.len()
        );
    }
    let max = |values: &[f64]| values.iter().copied().fold(0., f64::max);
    let result = json!({
        "n":n,"ratio":ratio,"scenario":scenario,"run":run,
        "inputSteps":steps,"visitedWindows":m.input.len(),"durationMs":ms(started.elapsed()),"appended":appended,
        "inputP95":p95(&m.input),"drawP95":p95(&m.draw),"drawGapP95":p95(&m.gaps),
        "inputMax":max(&m.input),"drawMax":max(&m.draw),"drawGapMax":max(&m.gaps),
        "rasterP95":p95(&m.raster),"uploadP95":p95(&m.upload),"rasterMs":m.raster,"uploadMs":m.upload,
        "dispatchLagP95":p95(&dispatch_lag),"dispatchLagMax":max(&dispatch_lag),"dispatchLagMs":dispatch_lag,
        "inputMs":m.input,"drawMs":m.draw,"drawGapMs":m.gaps,
        "plot":[f32::from(main.size.width)/scale,f32::from(main.size.height)/scale],
    });
    println!(
        "{n} {ratio}x {scenario} #{run}   {} windows   paint {:.2} ms  input {:.2} ms",
        m.input.len(),
        p95(&m.draw),
        p95(&m.input)
    );
    result
}

async fn live_modes(handle: Handle, cx: &mut AsyncApp) {
    for scenario in [
        "overview-live-wheel",
        "plot-live-wheel",
        "overview-history-wheel",
        "overview-full-wheel",
    ] {
        let plot = scenario == "plot-live-wheel";
        let reset = scenario == "overview-full-wheel";
        let history = scenario == "overview-history-wheel";
        let (surface, tail, left) = handle
            .update(cx, |driver, _, cx| {
                driver.desktop.update(cx, |view, cx| {
                    view.recording = true;
                    view.chart.reset_view();
                    let tail = view.data.last_x();
                    let left = view.data.x(0);
                    if history || reset {
                        view.chart.select(&view.data, tail * 0.5, tail - 1.);
                    }
                    cx.notify();
                    (
                        if plot {
                            view.chart.plot.get()
                        } else {
                            view.chart.overview.get()
                        },
                        tail,
                        left,
                    )
                })
            })
            .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(80))
            .await;
        let incoming = Incoming::start(handle, cx);
        dispatch(
            handle,
            PlatformInput::Scroll(ScrollEvent {
                position: point(
                    surface.left() + surface.size.width * 0.7,
                    surface.center().y,
                ),
                delta: ScrollDelta::Pixels(point(px(0.), px(if reset { -5000. } else { 120. }))),
                ..Default::default()
            }),
            cx,
        );
        let inspect = |cx: &mut AsyncApp| {
            handle
                .update(cx, |driver, _, cx| {
                    let view = driver.desktop.read(cx);
                    (view.chart.range(&view.data), view.data.last_x())
                })
                .unwrap()
        };
        let (initial, _) = inspect(cx);
        cx.background_executor()
            .timer(Duration::from_millis(450))
            .await;
        let count = incoming.finish(handle, cx).await;
        let ((a, b), end) = inspect(cx);
        assert!(count > 200 && end > tail);
        if reset {
            assert_eq!((a, b), (left, end));
        } else if plot {
            assert_eq!(b, end);
            assert!((b - a - (initial.1 - initial.0)).abs() < 1e-8);
        } else {
            assert_eq!((a, b), initial);
            if !history {
                let anchor = left + (tail - left) * 0.7;
                assert!(((anchor - a) / (b - a) - 0.7).abs() < 1e-6);
            }
        }
        println!("{scenario}: verified with {count} incoming samples");
    }
}

async fn exercise(handle: Handle, cx: &mut AsyncApp) {
    let append = std::env::args().any(|arg| arg == "--append");
    let rapid = std::env::args().any(|arg| arg == "--rapid");
    let mut results = Vec::new();
    for n in [200_000, 3_600_000] {
        let data = cx
            .background_spawn(async move { recording(n, append) })
            .await;
        for ratio in [1., 1.5] {
            handle
                .update(cx, |driver, window, cx| {
                    let scale = ratio / window.scale_factor();
                    window.resize(size(px(1520. * scale), px(920. * scale)));
                    driver.desktop.update(cx, |view, cx| {
                        view.prefs.values["uiScalePercent"] = json!(scale * 100.);
                        view.prefs.values["theme"] = "dark".into();
                        view.prefs.values["sampleRate"] = json!(1);
                        view.prefs.values["recordingTempSpool"] = false.into();
                        for name in ["showDpDn", "showCc", "chartFillEnabled"] {
                            view.prefs.values[name] = true.into();
                        }
                        for name in [
                            "opacityVoltage",
                            "opacityCurrent",
                            "opacityPower",
                            "opacityTemp",
                        ] {
                            view.prefs.values[name] = 18.into();
                        }
                        view.chart.reset_view();
                        view.feed.capture.lock().unwrap().data = data.clone();
                        view.data = data.clone();
                        cx.notify();
                    });
                })
                .unwrap();
            for scene in ["wheel", "navigator", "recording-wheel"] {
                for run in 0..2 {
                    results.push(measure(handle, cx, n, ratio, scene, run, append).await);
                }
            }
            if append {
                live_modes(handle, cx).await;
            }
            if rapid {
                results
                    .push(measure(handle, cx, n, ratio, "rapid-synthetic-wheel", 0, false).await);
            }
        }
    }
    let default_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../bench/results")
        .join(if append {
            "gpui-window-append.json"
        } else {
            "gpui-window.json"
        });
    let path = std::env::args_os()
        .skip_while(|arg| arg != "--output")
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or(default_path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let (gpu, device_scale) = handle
        .update(cx, |_, window, _| {
            (window.gpu_specs(), window.scale_factor())
        })
        .unwrap();
    let report = json!({
        "gpu":gpu,"deviceScale":device_scale,"viewport":[1520,920],
        "append":append,"rapid":rapid,
        "layer":"GPUI event dispatch to paint completion, including CPU layout and texture submission. Excludes physical display.",
        "results":results,
    });
    std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    cx.update(|cx| cx.quit());
}

pub fn run() {
    if cfg!(debug_assertions) {
        panic!("use --release for window measurements");
    }
    let temp = tempfile::tempdir().unwrap();
    std::env::set_var("LAPOWER_PROFILE_DIR", temp.path());
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx| {
            let handle = cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("laPower • GPUI benchmark".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    let desktop = cx.new(|cx| Desktop::create(window, cx));
                    cx.new(move |cx| {
                        cx.observe(&desktop, |_, _, cx| cx.notify()).detach();
                        Driver {
                            desktop,
                            meter: Default::default(),
                        }
                    })
                },
            );
            cx.activate(true);
            cx.spawn(async move |cx| {
                let _temp = temp;
                exercise(handle.await.unwrap(), cx).await;
            })
            .detach();
        });
}
