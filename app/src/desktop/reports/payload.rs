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
        peak = peak.max(point.amps());
        let dt = point.x - previous.x;
        if dt > 0.
            && dt <= step_limit(point.interval_ms)
            && (!point.segment.is_finite() || previous.segment == point.segment)
        {
            for (i, channel) in [0, 2].into_iter().enumerate() {
                let value = previous.values[channel];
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
        elapsed_s: data.last_x(),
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
    let mut projection = Projection::default();
    projection.update(
        data,
        0.,
        data.last_x(),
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
                Some((point.x * 1000.).round()),
                finite(values[0]),
                finite(values[1]),
                finite(values[2]),
                finite(values[3]),
            ]
        })
        .collect();
    VideoOverview {
        bucket_ms: ((data.last_x() * 1000. / 256.).ceil() as u64).max(1),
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
    let age = step_limit(data.nominal_ms);
    for i in 0..count {
        let t = data.last_x() * i as f64 / (count - 1).max(1) as f64;
        let values = data
            .window(0., t)
            .end
            .checked_sub(1)
            .map(|index| data.at(index))
            .filter(|point| t - point.x <= age)
            .map_or([f64::NAN; 8], |point| point.values);
        samples.t.push(t);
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
    let markers = data
        .markers
        .range(..data.len())
        .take(limit)
        .map(|(&index, label)| {
            let point = data.at(index);
            VideoMarker {
                t_s: point.x,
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
