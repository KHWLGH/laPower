// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! AdcQueue 1 kHz clock expansion, replay verification and fixed-grid poll timing.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use km003c::protocol::QueueSample;

#[derive(Default)]
pub(super) struct QueueDiagnostics {
    pub(super) holes: u64,
    replays: u64,
    reported: (u64, u64),
    last_report_us: u64,
}

impl QueueDiagnostics {
    pub(super) fn add(&mut self, holes: u64, replays: usize) {
        self.holes = self.holes.saturating_add(holes);
        self.replays = self.replays.saturating_add(replays as u64);
    }

    pub(super) fn report(&mut self, now_us: u64, final_report: bool) -> Option<(u64, u64)> {
        let totals = (self.holes, self.replays);
        if !final_report
            && (totals == self.reported || now_us.saturating_sub(self.last_report_us) < 5_000_000)
        {
            return None;
        }
        self.reported = totals;
        self.last_report_us = now_us;
        Some(totals)
    }
}

/// Expand the meter's wrapping 1 kHz sequence into host-relative microseconds.
#[derive(Clone, Default)]
pub(super) struct QueueClock {
    pub(super) last_seq: Option<u16>,
    pub(super) last_us: u64,
    pub(super) last_observed_us: u64,
    min_us: u64,
    holes: u64,
}

impl QueueClock {
    /// Fence subsequent samples so no reconstructed timestamp precedes a sealed control boundary.
    pub(super) fn fence(&mut self, boundary_us: u64) {
        self.min_us = self.min_us.max(boundary_us);
        if self.last_seq.is_some() {
            self.last_us = self.last_us.max(boundary_us);
            self.last_observed_us = self.last_observed_us.max(boundary_us);
        }
    }

    pub(super) fn observe(&mut self, sequence: u16, observed_us: u64, rate_index: u8) -> u64 {
        let step = match rate_index {
            0 => 500u64,
            1 => 100,
            2 => 20,
            _ => 1,
        };
        let Some(previous) = self.last_seq else {
            let timestamp = observed_us.max(self.min_us);
            self.last_seq = Some(sequence);
            self.last_us = timestamp;
            self.last_observed_us = timestamp;
            return timestamp;
        };
        let delta = u64::from(sequence.wrapping_sub(previous));
        if delta > 5000 {
            // A device reset or a long pause is not a meaningful continuation.
            let timestamp = observed_us.max(self.last_us).max(self.min_us);
            self.last_seq = Some(sequence);
            self.last_us = timestamp;
            self.last_observed_us = timestamp;
            return timestamp;
        }
        if delta > step {
            self.holes += delta / step - 1;
        }
        let predicted = self.last_us.saturating_add(delta * 1000);
        let timestamp = if predicted > observed_us {
            // Never publish a device timestamp in the future. This also pulls a fast
            // device back to the host clock immediately.
            observed_us
        } else {
            let lag = observed_us.saturating_sub(predicted);
            if lag > 5_000 {
                // A slow device clock may be corrected, but at no more than 1 ms per
                // second. Use host time elapsed since the previous observation so a
                // batched response cannot consume the entire correction budget.
                let observed_elapsed = observed_us.saturating_sub(self.last_observed_us);
                let correction = observed_elapsed / 1_000;
                predicted.saturating_add(correction).min(observed_us)
            } else {
                predicted
            }
        }
        .max(self.last_us)
        .max(self.min_us);
        self.last_seq = Some(sequence);
        self.last_us = timestamp;
        self.last_observed_us = observed_us;
        timestamp
    }

    pub(super) fn take_holes(&mut self) -> u64 {
        let holes = self.holes;
        self.holes = 0;
        holes
    }
}

fn nominal_step_us(rate_index: u8) -> u64 {
    match rate_index {
        0 => 500_000,
        1 => 100_000,
        2 => 20_000,
        _ => 1_000,
    }
}

/// Firmware can replay an old queue prefix. Verify its complete wire values before
/// omitting it, and validate the new timestamps before publishing any of the batch.
pub(super) fn queue_timestamps(
    clock: &mut QueueClock,
    recent: &VecDeque<QueueSample>,
    samples: &[QueueSample],
    received_us: u64,
    rate_index: u8,
) -> Result<(usize, Vec<u64>), String> {
    let mut skip = 0;
    if let Some(previous) = clock.last_seq {
        for sample in samples {
            let delta = sample.sequence.wrapping_sub(previous);
            if delta != 0 && delta < 0x8000 {
                break;
            }
            if !recent.contains(sample) {
                return Err("KM003C AdcQueue 返回无法核实的倒序样本；采集已停止".into());
            }
            skip += 1;
        }
    }
    let new_samples = &samples[skip..];
    if new_samples.is_empty() {
        return Ok((skip, Vec::new()));
    }
    let new_count = new_samples.len() as u64;
    let step_us = nominal_step_us(rate_index);
    let nominal_span = (new_count - 1).saturating_mul(step_us);
    let ideal_first_us = received_us.saturating_sub(nominal_span);

    // Spread compressed batches strictly monotonically inside the available host interval
    // instead of clamping leading samples onto `last_us` on normal USB jitter or barrier drains.
    let spread = if clock.last_seq.is_some() {
        let prev_us = clock.last_us.max(clock.min_us);
        let span = received_us.saturating_sub(prev_us);
        if span < new_count {
            return Err("KM003C AdcQueue 时间未递增；采集已停止".into());
        }
        (ideal_first_us <= prev_us).then_some((prev_us, span, true))
    } else {
        let floor_us = clock.min_us;
        if received_us < floor_us {
            return Err("KM003C AdcQueue 时间未递增；采集已停止".into());
        }
        let span = received_us - floor_us;
        if new_count > 1 && span < new_count - 1 {
            return Err("KM003C AdcQueue 时间未递增；采集已停止".into());
        }
        (ideal_first_us < floor_us).then_some((floor_us, span, false))
    };

    let mut next = clock.clone();
    let mut timestamps = Vec::with_capacity(new_samples.len());
    for (pos, sample) in new_samples.iter().enumerate() {
        if next.last_seq.is_some_and(|previous| {
            let delta = sample.sequence.wrapping_sub(previous);
            delta == 0 || delta >= 0x8000
        }) {
            return Err("KM003C AdcQueue 返回无法核实的倒序样本；采集已停止".into());
        }
        let observed_us = match spread {
            Some((base, span, exclusive_start)) => {
                if exclusive_start {
                    base + ((u128::from(span) * u128::from(pos as u64 + 1)) / u128::from(new_count))
                        as u64
                } else if new_count == 1 {
                    received_us
                } else {
                    base + ((u128::from(span) * u128::from(pos as u64)) / u128::from(new_count - 1))
                        as u64
                }
            }
            None => ideal_first_us + (pos as u64).saturating_mul(step_us),
        };
        let previous_us = next.last_seq.map(|_| next.last_us);
        let timestamp = next.observe(sample.sequence, observed_us, rate_index);
        if previous_us.is_some_and(|previous| timestamp <= previous) {
            return Err("KM003C AdcQueue 时间未递增；采集已停止".into());
        }
        timestamps.push(timestamp);
    }
    *clock = next;
    Ok((skip, timestamps))
}

/// Keep polls on a fixed grid; after a stall, restart the grid instead of bursting.
pub(super) fn next_on_grid(due: Instant, period: Duration, now: Instant) -> Instant {
    let next = due + period;
    if next <= now {
        now + period
    } else {
        next
    }
}

#[cfg(test)]
mod clock_tests {
    use super::*;

    fn sample(sequence: u16) -> QueueSample {
        QueueSample {
            sequence,
            marker: 0x3C,
            vbus_uv: 5_000_000,
            ibus_ua: 1_000_000,
            cc1_mv: 0,
            cc2_mv: 0,
            dp_mv: 0,
            dm_mv: 0,
        }
    }

    #[test]
    fn usb_jitter_batches_stay_strictly_monotonic_without_aborting() {
        // 21 samples in 20.0 ms (e.g. +0.1% meter clock or 1 ms USB SOF jitter).
        let mut clock = QueueClock::default();
        clock.observe(20, 100_000, 3);
        let recent = VecDeque::from([sample(20)]);
        let batch_21: Vec<_> = (21..=41).map(sample).collect();
        let (skip, ts) = queue_timestamps(&mut clock, &recent, &batch_21, 120_000, 3).unwrap();
        assert_eq!(skip, 0);
        assert_eq!(ts.len(), 21);
        assert!(ts[0] > 100_000);
        assert_eq!(*ts.last().unwrap(), 120_000);
        assert!(ts.windows(2).all(|w| w[0] < w[1]));

        // 20 samples in 19.0 ms immediately following.
        let batch_20: Vec<_> = (42..=61).map(sample).collect();
        let (skip, ts2) = queue_timestamps(&mut clock, &recent, &batch_20, 139_000, 3).unwrap();
        assert_eq!(skip, 0);
        assert_eq!(ts2.len(), 20);
        assert!(ts2[0] > 120_000);
        assert_eq!(*ts2.last().unwrap(), 139_000);
        assert!(ts2.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn immediate_barrier_partial_drains_stay_strictly_monotonic() {
        // 6 samples drained 4.8 ms after previous poll.
        let mut clock = QueueClock::default();
        clock.observe(100, 500_000, 3);
        let recent = VecDeque::from([sample(100)]);
        let batch_6: Vec<_> = (101..=106).map(sample).collect();
        let (_, ts) = queue_timestamps(&mut clock, &recent, &batch_6, 504_800, 3).unwrap();
        assert_eq!(ts.len(), 6);
        assert!(ts[0] > 500_000);
        assert_eq!(*ts.last().unwrap(), 504_800);
        assert!(ts.windows(2).all(|w| w[0] < w[1]));

        // 2 samples drained 0.9 ms after previous poll.
        let batch_2 = [sample(107), sample(108)];
        let (_, ts2) = queue_timestamps(&mut clock, &recent, &batch_2, 505_700, 3).unwrap();
        assert_eq!(ts2, [505_250, 505_700]);
    }

    #[test]
    fn fenced_fresh_clock_never_backdates_before_boundary() {
        // Simulates switching 100 Hz -> 1000 Hz after sealing a boundary at 10_000_000 us.
        let mut clock = QueueClock::default();
        clock.fence(10_000_000);
        let batch: Vec<_> = (1..=30).map(sample).collect();
        let (_, ts) =
            queue_timestamps(&mut clock, &VecDeque::new(), &batch, 10_025_000, 3).unwrap();
        assert_eq!(ts.len(), 30);
        assert!(ts[0] >= 10_000_000);
        assert_eq!(*ts.last().unwrap(), 10_025_000);
        assert!(ts.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn fenced_running_clock_prevents_lagging_samples_from_squashing_at_segment_start() {
        let mut clock = QueueClock::default();
        clock.observe(10, 10_000_000, 3);
        // Segment started at 10_003_000 us while device clock was 3 ms behind host.
        clock.fence(10_003_000);
        let batch: Vec<_> = (11..=30).map(sample).collect();
        let (_, ts) =
            queue_timestamps(&mut clock, &VecDeque::new(), &batch, 10_023_000, 3).unwrap();
        assert_eq!(ts.len(), 20);
        assert!(ts[0] > 10_003_000);
        assert_eq!(*ts.last().unwrap(), 10_023_000);
        assert!(ts.windows(2).all(|w| w[0] < w[1]));
    }
}
