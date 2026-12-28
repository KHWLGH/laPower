// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::*;
use crate::recording::{step_limit, Projection};

fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

fn summary(data: &Recording) -> VideoSummary {
    let mut previous = data.at(0);
    let mut peak = f64::NEG_INFINITY;
    let mut areas = [0.; 2];
    let mut weights = [0.; 2];
    for i in 0..data.len() {
        let point = data.at(i);
        let amps = point.amps();
        if amps.is_finite() {
            peak = peak.max(amps);
        }
        let dt = point.x - previous.x;
        if dt > 0.
            && dt <= step_limit(point.interval_ms)
            && (!point.segment.is_finite() || previous.segment == point.segment)
        {
            for (i, channel) in [0, 2].into_iter().enumerate() {
                let value = point.values[channel];
                if value.is_finite() {
                    areas[i] += value * dt;
                    weights[i] += dt;
                }
            }
        }
        previous = point;
    }
    let signals = &data.summary.signals;
    VideoSummary {
        elapsed_s: (data.last_x() - data.x(0)).max(0.),
        points: data.len() as u64,
        average_voltage_v: finite(areas[0] / weights[0]),
        average_power_w: finite(areas[1] / weights[1]),
        min_voltage_v: finite(signals[0].min),
        max_voltage_v: finite(signals[0].max),
        peak_current_a: finite(peak),
        max_temp_c: finite(signals[3].max),
        energy_wh: data.summary.energy.wh,
        capacity_mah: data.summary.energy.mah,
        has_temperature: signals[3].count != 0,
    }
}

fn overview(data: &Recording) -> VideoOverview {
    let x0 = data.x(0);
    let x1 = data.last_x();
    let span = (x1 - x0).max(0.);
    let mut projection = Projection::default();
    projection.update(
        data,
        x0,
        x1,
        256,
        [true, true, true, true, false, false, false, false],
    );
    let mut indices: Vec<_> = projection
        .lines
        .iter()
        .flatten()
        .map(|vertex| vertex.index)
        .collect();
    indices.sort_unstable();
    indices.dedup();
    let points = indices
        .into_iter()
        .map(|index| {
            let point = data.at(index);
            let values = point.values;
            [
                Some(((point.x - x0).max(0.) * 1000.).round()),
                finite(values[0]),
                finite(values[1]),
                finite(values[2]),
                finite(values[3]),
            ]
        })
        .collect();
    VideoOverview {
        bucket_ms: ((span * 1000. / 256.).ceil() as u64).max(1),
        points,
    }
}

fn frames(data: &Recording, count: usize) -> VideoFrames {
    let mut samples = VideoFrames {
        t: Vec::with_capacity(count),
        voltage: Vec::with_capacity(count),
        current: Vec::with_capacity(count),
        power: Vec::with_capacity(count),
        temperature: Vec::with_capacity(count),
    };
    let x0 = data.x(0);
    let x1 = data.last_x();
    let span = (x1 - x0).max(0.);
    for i in 0..count {
        let rel = span * i as f64 / (count - 1).max(1) as f64;
        let abs = if i + 1 == count && count > 1 {
            x1
        } else {
            x0 + rel
        };
        let values = data
            .window(x0, abs)
            .end
            .checked_sub(1)
            .map(|index| data.at(index))
            .filter(|point| abs - point.x <= step_limit(point.interval_ms))
            .map_or([f64::NAN; 8], |point| point.values);
        samples.t.push(rel);
        samples.voltage.push(finite(values[0]));
        samples.current.push(finite(values[1]));
        samples.power.push(finite(values[2]));
        samples.temperature.push(finite(values[3]));
    }
    samples
}

pub(in crate::desktop) fn build(
    data: &Recording,
    recording: bool,
    prefs: &Preferences,
    options: VideoOptions,
) -> VideoPayload {
    let t = |key| prefs.t(key);
    let limit = if !options.show_markers && !options.show_marker_details {
        0
    } else if options.report_type == ReportType::Image && options.image_layout == ImageLayout::Long
    {
        usize::MAX
    } else {
        MAX_MARKERS
    };
    let x0 = data.x(0);
    let markers = data
        .markers
        .range(..data.len())
        .take(limit)
        .map(|(&index, label)| {
            let point = data.at(index);
            VideoMarker {
                t_s: (point.x - x0).max(0.),
                label: label.clone(),
                voltage: finite(point.values[0]),
                current: finite(point.values[1]),
                power: finite(point.values[2]),
                temperature: finite(point.values[3]),
            }
        })
        .collect();
    let mut title = data.source.devices.clone();
    if title.is_empty() {
        title = "laPower".to_owned();
    }
    if title.len() > 64 {
        while title.len() > 61 {
            title.pop();
        }
        title.push('…');
    }
    let header = VideoHeader {
        title,
        status: t(if recording {
            "recording"
        } else {
            "videoSnapshotComplete"
        }),
        status_kind: if recording { "recording" } else { "complete" }.into(),
    };
    let labels = VideoLabels {
        eyebrow: "laPower".into(),
        chart: t("videoChart"),
        breakpoints: t("videoBreakpoints"),
        power: t("power"),
        voltage: t("voltage"),
        current: t("current"),
        temperature: t("temperature"),
        capacity: t("videoCapacity"),
        points: t("videoPoints"),
        no_series: t("videoNoSeries"),
        missing: t("videoMissing"),
        unit_w: "W".into(),
        unit_v: "V".into(),
        unit_a: "A".into(),
        unit_c: "°C".into(),
        unit_wh: "Wh".into(),
        average: t("videoAverage"),
        maximum: t("videoMaximum"),
        range: t("videoRange"),
        energy: t("videoEnergy"),
    };
    VideoPayload {
        options,
        header,
        labels,
        palette: palette(prefs, options.theme),
        summary: summary(data),
        overview: overview(data),
        frames: frames(data, options.frames()),
        markers,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build, frames, summary, Acceleration, Codec, Format, ImageLayout, Preferences, Quality,
        Recording, ReportType, Theme, VideoOptions, MAX_OVERVIEW_POINTS,
    };
    use crate::recording::Point;

    fn sample(x: f64, v: f64, a: f64, w: f64, interval_ms: f64) -> Point {
        Point {
            x,
            wall_ms: 1_700_000_000_000. + x * 1000.,
            values: [v, a, w, 30., 0., 0., 0., 0.],
            interval_ms,
            segment: 1.,
            magnitude: f64::NAN,
        }
    }

    fn options(duration_s: u32) -> VideoOptions {
        VideoOptions {
            report_type: ReportType::Video,
            image_layout: ImageLayout::Widescreen,
            show_markers: true,
            show_marker_details: true,
            width: 1280,
            height: 720,
            fps: 24,
            codec: Codec::H264,
            acceleration: Acceleration::Auto,
            quality: Quality::High,
            format: Format::Mp4,
            duration_s,
            theme: Theme::Light,
            visible_series: [true; 4],
        }
    }

    #[test]
    fn non_zero_and_negative_start_recordings_anchor_to_first_sample_and_validate() {
        let prefs = Preferences::default();
        for x0 in [3723.5, -10.0] {
            let mut data = Recording::default();
            for i in 0..3000 {
                let x = x0 + i as f64 * 0.01;
                data.push(sample(x, 5. + (i % 7) as f64 * 0.1, 1.5, 7.5, 10.));
            }
            data.markers_mut().insert(1500, "midpoint".into());
            let payload = build(&data, false, &prefs, options(1));
            payload.validate().unwrap();
            let span = data.last_x() - x0;
            assert!((payload.summary.elapsed_s - span).abs() < 1e-9);
            assert_eq!(payload.overview.points[0][0], Some(0.));
            assert!(payload.overview.points.len() <= MAX_OVERVIEW_POINTS);
            assert_eq!(payload.frames.t[0], 0.);
            assert!(payload.frames.voltage[0].is_some());
            assert!(payload.frames.voltage.last().unwrap().is_some());
            assert!((payload.markers[0].t_s - 15.0).abs() < 1e-9);
        }
    }

    #[test]
    fn summary_uses_right_endpoint_integration_and_ignores_infinite_current_peak() {
        let mut data = Recording::default();
        data.push(sample(0., 5., 1., 5., 10.));
        data.push(sample(0.01, 5., f64::INFINITY, 5., 10.));
        // Rate switches to 5000 ms (step_limit = 40 s): the 5 s interval belongs to the 20 V / 100 W point.
        data.push(sample(5.01, 20., 5., 100., 5000.));

        let roll = summary(&data);
        let expected_v = (5. * 0.01 + 20. * 5.) / 5.01;
        let expected_w = (5. * 0.01 + 100. * 5.) / 5.01;
        assert!((roll.average_voltage_v.unwrap() - expected_v).abs() < 1e-12);
        assert!((roll.average_power_w.unwrap() - expected_w).abs() < 1e-12);
        assert_eq!(roll.peak_current_a, Some(5.));
    }

    #[test]
    fn frames_gap_filter_uses_per_point_interval_across_rate_changes() {
        // Start fast (10 ms -> nominal_ms = 10 ms), then slow to 10000 ms (step_limit = 80 s).
        let mut slow = Recording::default();
        slow.push(sample(0., 5., 1., 5., 10.));
        slow.push(sample(10., 9., 2., 18., 10000.));
        slow.push(sample(20., 9., 2., 18., 10000.));
        let sampled = frames(&slow, 5); // t = 0, 5, 10, 15, 20
        assert_eq!(sampled.voltage[3], Some(9.));

        // Start slow (10000 ms -> nominal_ms = 10000 ms), then fast (10 ms -> step_limit = 2 s) with a 10 s gap.
        let mut gapped = Recording::default();
        gapped.push(sample(0., 5., 1., 5., 10000.));
        gapped.push(sample(10., 9., 2., 18., 10.));
        gapped.push(sample(20., 9., 2., 18., 10.));
        let sampled = frames(&gapped, 5); // t = 0, 5, 10, 15, 20
        assert_eq!(sampled.voltage[1], Some(5.));
        assert_eq!(sampled.voltage[3], None);
    }
}
