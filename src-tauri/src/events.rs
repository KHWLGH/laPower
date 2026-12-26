// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Delivery adapters for the shared reader and CDC workers. Native samples go
//! straight into the recording store on the consumer thread. Painting can sleep.
use crate::pd_capture::PdEvent;
use crate::recording::{point_limit, Point, Recording, Values};
use crate::stream::{End, Open, Sample};
use async_channel::Sender;
use serde::Serialize;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[derive(Clone)]
pub(crate) enum Output {
    Native(Arc<Feed>),
    #[cfg(feature = "webview")]
    Web(tauri::AppHandle),
}

impl Output {
    pub fn open(&self, open: Open) -> Result<(), String> {
        match self {
            Self::Native(feed) => {
                let mut state = feed.capture.lock().map_err(|_| "capture lock poisoned")?;
                state.generation = open.generation;
                state.seq = 0;
                state.ended = false;
                state.live = None;
                state.segment = None;
                state.failed = false;
                Ok(())
            }
            #[cfg(feature = "webview")]
            Self::Web(_) => self.emit("device-stream-open", open),
        }
    }

    pub fn batch(
        &self,
        samples: &[Sample],
        pds: &[PdEvent],
        end: Option<&End>,
        consumed: &AtomicU64,
    ) -> Result<(), String> {
        match self {
            Self::Native(feed) => feed.consume(samples, pds, end, consumed),
            #[cfg(feature = "webview")]
            Self::Web(app) => crate::stream_commands::emit_device_outgoing(app, samples, pds, end),
        }
    }

    /// Only infrequent control/progress notifications share the IPC schema.
    pub fn emit<T: Serialize + Clone>(&self, name: &'static str, value: T) -> Result<(), String> {
        match self {
            Self::Native(feed) => {
                let value = serde_json::to_value(value).map_err(|e| e.to_string())?;
                if name == "temp-data" {
                    let mut capture = feed.capture.lock().map_err(|_| "capture lock poisoned")?;
                    capture.external = value.as_f64();
                    feed.changed();
                } else {
                    if name == "temp-disconnected" {
                        feed.capture
                            .lock()
                            .map_err(|_| "capture lock poisoned")?
                            .external = None;
                    }
                    feed.send(Notice::Control(name, value));
                }
                Ok(())
            }
            #[cfg(feature = "webview")]
            Self::Web(app) => {
                use tauri::Emitter;
                app.emit(name, value).map_err(|error| error.to_string())
            }
        }
    }
}

pub(crate) enum Notice {
    Refresh,
    Pause {
        generation: u64,
        segment: u64,
        reason: &'static str,
    },
    NearLimit {
        generation: u64,
        segment: u64,
        used: usize,
        limit: usize,
    },
    End(End),
    Pd {
        generation: u64,
        through: u64,
    },
    Divider {
        generation: u64,
        time: u64,
    },
    Control(&'static str, Value),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Limits {
    pub signed: bool,
    pub device_temp: bool,
    pub auto_pause: Option<(usize, f64, f64)>,
    pub limit_mb: usize,
}

struct Segment {
    id: u64,
    base: f64,
    below_since: Option<u64>,
    stopping: bool,
    warned: bool,
}

#[derive(Default)]
pub(crate) struct Capture {
    pub data: Recording,
    pub live: Option<Values>,
    pub external: Option<f64>,
    limits: Limits,
    pub generation: u64,
    pub seq: u64,
    pub ended: bool,
    pub failed: bool,
    segment: Option<Segment>,
    next_id: u64,
}

impl Capture {
    pub fn set_limits(&mut self, next: Limits) {
        if self.limits.auto_pause != next.auto_pause {
            if let Some(segment) = &mut self.segment {
                segment.below_since = None;
            }
        }
        self.limits = next;
    }

    pub fn active_segment(&self) -> Option<u64> {
        self.segment.as_ref().map(|seg| seg.id)
    }

    pub fn begin(&mut self) -> u64 {
        let previous = self
            .data
            .len()
            .checked_sub(1)
            .map_or(0., |i| self.data.at(i).segment);
        // IDs in older CSV files may be any f64. Never let one round the
        // next live segment back to the same value and bridge a pause.
        if (0.0..(1_u64 << 53) as f64 - 1.).contains(&previous) {
            self.next_id = self.next_id.max(previous as u64);
        }
        self.next_id = self.next_id % ((1_u64 << 53) - 1) + 1;
        if self.next_id as f64 == previous {
            self.next_id = 1;
        }
        self.segment = Some(Segment {
            id: self.next_id,
            base: self.data.last_x(),
            below_since: None,
            stopping: false,
            warned: false,
        });
        self.next_id
    }

    pub fn pause(&mut self) {
        self.segment = None;
    }

    pub fn recording(&self) -> bool {
        self.segment.is_some()
    }

    pub fn full(&self) -> bool {
        self.data.len() >= point_limit(self.limits.limit_mb)
    }

    fn append(&mut self, sample: &Sample) -> Result<Option<Notice>, String> {
        if self.generation != sample.generation || self.ended || self.failed {
            return Err("invalid or retired stream generation".into());
        }
        if sample.seq <= self.seq {
            return Ok(None);
        }
        if sample.seq != self.seq + 1 {
            return Err(format!(
                "stream gap, expected {}, received {}",
                self.seq + 1,
                sample.seq
            ));
        }
        let d = &sample.data;
        let magnitude = |value: f32, mean: Option<f32>| {
            f64::from(
                mean.filter(|v| v.is_finite() && *v >= value.abs())
                    .unwrap_or(value.abs()),
            )
        };
        let amps = magnitude(d.current, sample.current_abs);
        let watts = magnitude(d.power, sample.power_abs);
        let line_voltage = |line: Option<f32>| {
            line.filter(|v| (0.0..=60.0).contains(v))
                .map_or(f64::NAN, f64::from)
        };
        let temp = if self.limits.device_temp {
            d.temperature.map(f64::from)
        } else {
            self.external
        };
        let values = [
            f64::from(d.voltage),
            if self.limits.signed {
                f64::from(d.current)
            } else {
                amps
            },
            watts,
            temp.filter(|v| v.is_finite()).unwrap_or(f64::NAN),
            line_voltage(d.dp),
            line_voltage(d.dn),
            f64::from(d.cc1),
            f64::from(d.cc2),
        ];
        let mut notice = None;
        if sample.segment != 0 {
            let segment = self
                .segment
                .as_mut()
                .filter(|seg| seg.id == sample.segment)
                .ok_or("unexpected recording segment")?;
            let elapsed =
                sample.received_us.saturating_sub(sample.segment_start_us) as f64 / 1_000_000.;
            let x = segment.base + elapsed;
            if x < self.data.last_x() {
                return Err("non-monotonic sample time".into());
            }
            self.data.push(Point {
                x,
                wall_ms: sample.wall_anchor_ms as f64 + sample.received_us as f64 / 1000.,
                values,
                interval_ms: sample.rate_ms as f64,
                segment: segment.id as f64,
                magnitude: if amps > values[1].abs() {
                    amps
                } else {
                    f64::NAN
                },
            });
            if !segment.stopping {
                let mut pause = None;
                if let Some((channel, limit, duration)) = self.limits.auto_pause {
                    let v = if channel == 1 { amps } else { values[channel] };
                    if v <= limit {
                        let first = *segment.below_since.get_or_insert(sample.received_us);
                        if sample.received_us.saturating_sub(first) as f64 >= duration * 1_000_000.
                        {
                            pause = Some("autoPause");
                        }
                    } else {
                        segment.below_since = None;
                    }
                } else {
                    segment.below_since = None;
                }
                let used = self.data.len();
                let limit = point_limit(self.limits.limit_mb);
                if used >= limit {
                    pause = Some("recordLimit");
                }
                if let Some(reason) = pause {
                    segment.stopping = true;
                    notice = Some(Notice::Pause {
                        generation: self.generation,
                        segment: segment.id,
                        reason,
                    });
                } else if !segment.warned && used >= limit * 9 / 10 {
                    segment.warned = true;
                    notice = Some(Notice::NearLimit {
                        generation: self.generation,
                        segment: segment.id,
                        used,
                        limit,
                    });
                }
            }
        }
        self.live = Some(values);
        self.seq = sample.seq;
        Ok(notice)
    }
}

/// The emitter owns the only write cursor for a generation. ACK never needs the
/// device-task lock, which may already be held by the worker joining the reader.
pub(crate) struct Feed {
    pub capture: Mutex<Capture>,
    pub dirty: AtomicBool,
    progress: Condvar,
    sender: Sender<Notice>,
}

impl Feed {
    pub fn new(sender: Sender<Notice>) -> Self {
        Self {
            capture: Mutex::new(Capture::default()),
            progress: Condvar::new(),
            dirty: AtomicBool::new(false),
            sender,
        }
    }

    fn send(&self, notice: Notice) {
        let _ = self.sender.try_send(notice);
    }

    fn changed(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            self.send(Notice::Refresh);
        }
    }

    fn consume(
        &self,
        samples: &[Sample],
        pds: &[PdEvent],
        end: Option<&End>,
        consumed: &AtomicU64,
    ) -> Result<(), String> {
        let mut state = self.capture.lock().map_err(|_| "capture lock poisoned")?;
        for sample in samples {
            match state.append(sample) {
                Ok(Some(notice)) => self.send(notice),
                Ok(None) => {}
                Err(error) => {
                    state.failed = true;
                    self.progress.notify_all();
                    return Err(error);
                }
            }
        }
        if !samples.is_empty() {
            consumed.store(state.seq, Ordering::Release);
            self.changed();
            self.progress.notify_all();
        }
        // A notification is only a high-water mark. The source of truth for PD
        // is the generation-checked log, including frames buffered under pressure.
        let mut horizon = None;
        for event in pds {
            if event.divider {
                if let Some((generation, through)) = horizon.take() {
                    self.send(Notice::Pd {
                        generation,
                        through,
                    });
                }
                self.send(Notice::Divider {
                    generation: event.gen,
                    time: event.t,
                });
            } else if let Some(seq) = event.seq {
                horizon = Some((event.gen, seq));
            }
        }
        if let Some((generation, through)) = horizon {
            self.send(Notice::Pd {
                generation,
                through,
            });
        }
        if let Some(end) = end {
            state.ended = true;
            state.pause();
            state.live = None;
            self.progress.notify_all();
            if end.generation != state.generation || end.last_seq != state.seq {
                state.failed = true;
                return Err(format!(
                    "stream ended at {}, consumed {}",
                    end.last_seq, state.seq
                ));
            }
            self.send(Notice::End(end.clone()));
        }
        Ok(())
    }

    pub fn wait_through(&self, generation: u64, seq: u64) -> Result<(), String> {
        let state = self.capture.lock().map_err(|_| "capture lock poisoned")?;
        let (state, _) = self
            .progress
            .wait_timeout_while(state, Duration::from_secs(8), |s| {
                s.generation == generation && !s.ended && !s.failed && s.seq < seq
            })
            .map_err(|_| "capture lock poisoned")?;
        if state.generation != generation || state.failed || state.seq < seq {
            return Err(format!("recording boundary {seq}, consumed {}", state.seq));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::sample_at;

    fn connected() -> (Output, Arc<Feed>) {
        let feed = Arc::new(Feed::new(async_channel::unbounded().0));
        let out = Output::Native(feed.clone());
        out.open(Open {
            generation: 1,
            wall_anchor_ms: 0,
        })
        .unwrap();
        feed.capture.lock().unwrap().begin();
        (out, feed)
    }

    #[test]
    fn native_ack_follows_committed_tail_and_rejects_holes() {
        let (out, feed) = connected();
        let ack = AtomicU64::new(0);
        let mut sample = sample_at(10_000, -2.);
        sample.seq = 1;
        out.batch(&[sample.clone(), sample.clone()], &[], None, &ack)
            .unwrap();
        assert_eq!(ack.load(Ordering::Acquire), 1);
        sample.seq = 3;
        assert!(out.batch(&[sample], &[], None, &ack).is_err());
        assert_eq!(ack.load(Ordering::Acquire), 1);
        assert_eq!(feed.capture.lock().unwrap().data.len(), 1);
        assert!(feed.wait_through(1, 3).is_err());
    }

    #[test]
    fn preview_not_recorded_pause_tail_preserved_and_end_verified() {
        let (out, feed) = connected();
        let ack = AtomicU64::new(0);
        let mut first = sample_at(10_000, -2.);
        first.seq = 1;
        first.segment = 0;
        let mut last = sample_at(20_000, -2.);
        last.seq = 2;
        let end = End {
            generation: 1,
            last_seq: 2,
            error: None,
        };
        out.batch(&[first, last], &[], Some(&end), &ack).unwrap();
        assert_eq!(ack.load(Ordering::Acquire), 2);
        feed.wait_through(1, 2).unwrap();
        let capture = feed.capture.lock().unwrap();
        assert_eq!(capture.data.len(), 1);
        assert_eq!(capture.data.at(0).values[1], 2.);
        assert!(capture.ended);
    }
}
