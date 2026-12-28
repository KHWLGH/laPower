// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Delivery adapters for the shared reader and CDC workers. Native samples go
//! straight into the recording store on the consumer thread. Painting can sleep.
use crate::pd_capture::PdEvent;
use crate::recording::{point_limit, Point, Recording, Values};
use crate::stream::{End, Sample};
use async_channel::Sender;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub(crate) enum TriggerUpdate {
    Text(String),
    Detection(Box<km003c::DetectionReport>),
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
    TemperatureLost,
    StreamError {
        generation: u64,
        error: String,
    },
    HighRateFailed {
        generation: u64,
        error: String,
    },
    PdmClosed {
        generation: u64,
    },
    TriggerProgress {
        generation: u64,
        request: String,
        update: TriggerUpdate,
    },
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
        const MAX_SEGMENT: u64 = (1_u64 << 53) - 1;
        // Leave headroom below 2^53 so importing a CSV with a near-limit segment ID
        // cannot push `next_id` onto the wrap boundary and break monotonic segment
        // checks in the reader on subsequent pause/resume.
        const IMPORT_FOLLOW_CAP: u64 = 1_u64 << 52;
        let previous = self
            .data
            .len()
            .checked_sub(1)
            .map_or(0., |i| self.data.at(i).segment);
        // IDs in older CSV files may be any f64. Never let one round the
        // next live segment back to the same value and bridge a pause.
        if (0.0..IMPORT_FOLLOW_CAP as f64).contains(&previous) {
            self.next_id = self.next_id.max(previous as u64);
        }
        self.next_id = self.next_id % MAX_SEGMENT + 1;
        if self.next_id as f64 == previous {
            self.next_id = self.next_id % MAX_SEGMENT + 1;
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
            // An automatic pause closes the recording immediately after its triggering
            // sample. Until the reader confirms the boundary, consume the tail as live
            // preview. A manual pause still records every sample through its boundary.
            if segment.stopping {
                self.live = Some(values);
                self.seq = sample.seq;
                return Ok(None);
            }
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
            let mut pause = None;
            if let Some((channel, limit, duration)) = self.limits.auto_pause {
                let v = if channel == 1 { amps } else { values[channel] };
                if v <= limit {
                    let first = *segment.below_since.get_or_insert(sample.received_us);
                    if sample.received_us.saturating_sub(first) as f64 >= duration * 1_000_000. {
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

    pub fn open(&self, generation: u64) -> Result<(), String> {
        let mut state = self.capture.lock().map_err(|_| "capture lock poisoned")?;
        state.generation = generation;
        state.seq = 0;
        state.ended = false;
        state.live = None;
        state.segment = None;
        state.failed = false;
        Ok(())
    }

    pub fn fail(&self, generation: u64) {
        if let Ok(mut state) = self.capture.lock() {
            if state.generation == generation {
                state.failed = true;
                state.pause();
                state.live = None;
            }
        }
        self.progress.notify_all();
    }

    pub fn temperature(&self, reading: Option<f32>) {
        if let Ok(mut capture) = self.capture.lock() {
            capture.external = reading.map(f64::from);
        }
        if reading.is_some() {
            self.changed();
        } else {
            self.send(Notice::TemperatureLost);
        }
    }

    pub fn send(&self, notice: Notice) {
        let _ = self.sender.try_send(notice);
    }

    fn changed(&self) {
        if !self.dirty.swap(true, Ordering::AcqRel) {
            self.send(Notice::Refresh);
        }
    }

    pub fn consume(
        &self,
        samples: &[Sample],
        pds: &[Arc<PdEvent>],
        end: Option<&End>,
        consumed: &AtomicU64,
    ) -> Result<(), String> {
        let mut state = self.capture.lock().map_err(|_| "capture lock poisoned")?;
        let before_seq = state.seq;
        for sample in samples {
            match state.append(sample) {
                Ok(Some(notice)) => self.send(notice),
                Ok(None) => {}
                Err(error) => {
                    if state.seq > before_seq {
                        consumed.store(state.seq, Ordering::Release);
                        self.changed();
                    }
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

    fn connected() -> Feed {
        let feed = Feed::new(async_channel::unbounded().0);
        feed.open(1).unwrap();
        feed.capture.lock().unwrap().begin();
        feed
    }

    #[test]
    fn native_ack_follows_committed_tail_and_rejects_holes() {
        let feed = connected();
        let ack = AtomicU64::new(0);
        let mut sample = sample_at(10_000, -2.);
        sample.seq = 1;
        feed.consume(&[sample.clone(), sample.clone()], &[], None, &ack)
            .unwrap();
        assert_eq!(ack.load(Ordering::Acquire), 1);
        sample.seq = 3;
        assert!(feed.consume(&[sample], &[], None, &ack).is_err());
        assert_eq!(ack.load(Ordering::Acquire), 1);
        assert_eq!(feed.capture.lock().unwrap().data.len(), 1);
        assert!(feed.wait_through(1, 3).is_err());
    }

    #[test]
    fn preview_not_recorded_pause_tail_preserved_and_end_verified() {
        let feed = connected();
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
        feed.consume(&[first, last], &[], Some(&end), &ack).unwrap();
        assert_eq!(ack.load(Ordering::Acquire), 2);
        feed.wait_through(1, 2).unwrap();
        let capture = feed.capture.lock().unwrap();
        assert_eq!(capture.data.len(), 1);
        assert_eq!(capture.data.at(0).values[1], 2.);
        assert!(capture.ended);
    }

    #[test]
    fn automatic_pause_records_the_trigger_then_consumes_the_tail_as_preview() {
        let (tx, rx) = async_channel::unbounded();
        let feed = Feed::new(tx);
        feed.open(1).unwrap();
        let ack = AtomicU64::new(0);
        {
            let mut capture = feed.capture.lock().unwrap();
            capture.set_limits(Limits {
                signed: true,
                auto_pause: Some((1, 1., 0.)),
                ..Limits::default()
            });
            capture.begin();
        }
        let mut first = sample_at(0, -0.5);
        first.seq = 1;
        first.current_abs = Some(2.);
        let mut trigger = sample_at(10_000, -1.);
        trigger.seq = 2;
        let mut tail = sample_at(20_000, -0.25);
        tail.seq = 3;
        feed.consume(&[first, trigger, tail], &[], None, &ack)
            .unwrap();
        feed.wait_through(1, 3).unwrap();
        assert_eq!(ack.load(Ordering::Acquire), 3);
        assert!(matches!(
            rx.try_recv(),
            Ok(Notice::Pause {
                generation: 1,
                segment: 1,
                reason: "autoPause"
            })
        ));
        assert!(matches!(rx.try_recv(), Ok(Notice::Refresh)));
        assert!(rx.is_empty());
        let mut capture = feed.capture.lock().unwrap();
        assert_eq!(capture.data.len(), 2);
        assert_eq!(capture.data.at(1).values[1], -1.);
        assert_eq!(capture.live.unwrap()[1], -0.25);
        capture.pause();
        let mut resumed = sample_at(80_000, 2.);
        resumed.seq = 4;
        resumed.segment_start_us = 70_000;
        resumed.segment = capture.begin();
        let previous = capture.data.summary.energy;
        drop(capture);
        feed.consume(&[resumed], &[], None, &ack).unwrap();
        let state = feed.capture.lock().unwrap();
        assert_eq!(state.data.len(), 3);
        assert_eq!(state.data.last_x(), 0.02);
        assert_eq!(state.data.summary.energy, previous);
    }

    #[test]
    fn native_values_preserve_gross_energy_temperature_sources_and_missing_lines() {
        let feed = connected();
        let ack = AtomicU64::new(0);
        let mut sample = sample_at(0, -0.25);
        sample.data.temperature = Some(26.5);
        sample.data.dp = Some(60.1);
        sample.data.dn = Some(2.5);
        sample.seq = 1;
        feed.consume(std::slice::from_ref(&sample), &[], None, &ack)
            .unwrap();
        feed.temperature(Some(18.));
        feed.capture.lock().unwrap().set_limits(Limits {
            signed: true,
            ..Limits::default()
        });
        sample.seq = 2;
        sample.rate_ms = 5000;
        sample.received_us = 5_000_000;
        sample.current_abs = Some(2.);
        sample.power_abs = Some(10.);
        feed.consume(std::slice::from_ref(&sample), &[], None, &ack)
            .unwrap();
        feed.temperature(None);
        feed.capture.lock().unwrap().set_limits(Limits {
            signed: true,
            device_temp: true,
            ..Limits::default()
        });
        sample.seq = 3;
        sample.received_us = 10_000_000;
        sample.current_abs = Some(-1.);
        sample.power_abs = Some(f32::NAN);
        feed.consume(&[sample], &[], None, &ack).unwrap();
        let state = feed.capture.lock().unwrap();
        let data = &state.data;
        assert!(data.at(0).values[3].is_nan());
        let middle = data.at(1);
        assert_eq!(middle.values[1..4], [-0.25, 10., 18.]);
        assert_eq!(middle.amps(), 2.);
        assert!(middle.values[4].is_nan());
        assert_eq!(middle.values[5], 2.5);
        assert_eq!(data.at(2).amps(), 0.25);
        assert_eq!(data.at(2).values[2..4], [1.25, 26.5]);
        assert!((data.summary.energy.wh - 11.25 * 5. / 3600.).abs() < 1e-12);
        assert!((data.stats(0..2).energy.mah - 2000. * 5. / 3600.).abs() < 1e-12);
    }

    #[test]
    fn missing_final_sample_and_stale_generation_cannot_complete_a_session() {
        let ack = AtomicU64::new(0);
        for (generation, last_seq) in [(1, 2), (2, 1)] {
            let feed = connected();
            let mut sample = sample_at(10_000, 2.);
            sample.seq = 1;
            let end = End {
                generation,
                last_seq,
                error: None,
            };
            assert!(feed.consume(&[sample], &[], Some(&end), &ack).is_err());
            assert!(feed.wait_through(1, 1).is_err());
            assert_eq!(ack.load(Ordering::Acquire), 1);
            assert_eq!(feed.capture.lock().unwrap().data.len(), 1);
        }
    }

    #[test]
    fn partial_batch_failure_publishes_committed_prefix_and_dirty_flag() {
        let (tx, rx) = async_channel::unbounded();
        let feed = Feed::new(tx);
        feed.open(1).unwrap();
        feed.capture.lock().unwrap().begin();
        let ack = AtomicU64::new(0);
        let mut s1 = sample_at(10_000, 1.0);
        s1.seq = 1;
        let mut s2 = sample_at(20_000, 1.5);
        s2.seq = 2;
        let mut gap = sample_at(30_000, 2.0);
        gap.seq = 4;
        assert!(feed.consume(&[s1, s2, gap], &[], None, &ack).is_err());
        assert_eq!(ack.load(Ordering::Acquire), 2);
        assert!(feed.dirty.load(Ordering::Acquire));
        assert!(matches!(rx.try_recv(), Ok(Notice::Refresh)));
        let capture = feed.capture.lock().unwrap();
        assert!(capture.failed);
        assert_eq!(capture.seq, 2);
        assert_eq!(capture.data.len(), 2);
    }

    #[test]
    fn segment_begin_avoids_one_collision_and_near_limit_csv_wraparound() {
        let mut capture = Capture::default();
        let mut point = Point {
            x: 0.0,
            wall_ms: 1_000.0,
            values: [5.0, 1.0, 5.0, f64::NAN, f64::NAN, f64::NAN, 0.0, 0.0],
            interval_ms: 10.0,
            segment: 1.0,
            magnitude: f64::NAN,
        };
        capture.data.push(point);
        capture.next_id = (1_u64 << 53) - 1;
        let wrapped = capture.begin();
        assert_ne!(wrapped as f64, 1.0, "must not collide with previous == 1.0");
        assert_eq!(wrapped, 2);

        let mut near_limit = Capture::default();
        point.segment = ((1_u64 << 53) - 2) as f64;
        near_limit.data.push(point);
        let first = near_limit.begin();
        assert_ne!(first as f64, point.segment);
        near_limit.pause();
        let second = near_limit.begin();
        assert!(
            second > first,
            "resume after near-limit CSV import must keep strictly increasing segment IDs"
        );
    }
}
