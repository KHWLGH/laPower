// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Synthetic load steps and PD negotiations, isolated from all live transports.
use super::*;
use crate::recording::Point;
use crate::{DeviceFamily, DeviceInfo};

const EPOCH_MS: u64 = 1_791_086_400_000;

fn measurement(i: u32) -> Point {
    let t = f64::from(i) / 100.;
    let noise = |salt: u32| {
        let seed = i ^ 0x6d2b79f5 ^ salt.wrapping_mul(0x9e3779b1);
        f64::from(seed.wrapping_mul(0x045d9f3b)) / f64::from(u32::MAX) - 0.5
    };
    let voltage = match i {
        0..1200 => 5.,
        1200..3500 => 9.,
        3500..6000 => 12.,
        _ => 15.,
    } + (t * 3.1).sin() * 0.018
        + noise(1) * 0.02;
    let current = match i {
        0..800 => 0.32,
        800..3500 => 1.35,
        3500..6000 => 1.85,
        6000..8500 => 2.2,
        8500..10000 => 3.2,
        _ => 0.8 + 2.7 * (-(t - 100.) / 2600.).exp(),
    } + noise(3) * 0.05
        + (t * 1.7).sin() * 0.02;
    let temperature = 26. + 3.3 * current + 6. * (1. - (-t / 150.).exp()) + noise(4) * 0.05;
    Point {
        x: t,
        wall_ms: EPOCH_MS as f64 + t * 1000.,
        values: [
            voltage,
            current,
            voltage * current,
            temperature,
            if t < 12. { 0.6 } else { 2.7 + noise(5) * 0.03 },
            if t < 12. { 0.08 } else { 2.7 + noise(6) * 0.03 },
            1.62 + (t * 0.35).sin() * 0.025,
            0.32 + noise(7) * 0.02,
        ],
        interval_ms: 10.,
        segment: 1.,
        magnitude: f64::NAN,
    }
}

fn device() -> DeviceInfo {
    DeviceInfo {
        path: "showcase:km003c".into(),
        vid: 0x5fc9,
        pid: 0x0063,
        serial_number: Some("KM003C-DEMO-001".into()),
        usb_port: Some("4-5".into()),
        manufacturer: Some("ChargerLAB".into()),
        product: Some("KM003C".into()),
        model_name: "POWER-Z KM003C".into(),
        display_name: "POWER-Z KM003C (USB 4-5)".into(),
        model_description: None,
        interface_description: None,
        interface_number: 0,
        usage_page: 0,
        family: DeviceFamily::Km003c,
        controls: true,
        max_rate_hz: 1000,
    }
}

fn negotiations(view: &mut Desktop, cx: &mut Context<Desktop>) -> gpui::Result<()> {
    let frames: Vec<Vec<u8>> = serde_json::from_str(include_str!("pd-frames.json"))?;
    let mut parser = witrn_hid::Parser::new();
    let mut log = view.backend.pd_log.lock().unwrap();
    for (step, at) in [1000, 12000, 35000, 60000].into_iter().enumerate() {
        for (i, frame) in [0, 1, step + 2, 7, 8, 9, 10].into_iter().enumerate() {
            let mut bytes = frames[frame].clone();
            bytes.resize(64, 0);
            let meta = witrn_hid::decode_pd_report(&mut parser, &bytes).expect("valid PD fixture");
            let ms = at + i as u64 * 45;
            let values = measurement((ms / 10) as u32).values;
            log.push_message(
                EPOCH_MS + ms,
                bytes,
                meta,
                Some(values[0] as f32),
                Some(values[1] as f32),
            )
            .expect("fixture fits in PD log");
        }
    }
    let through = log.last_seq(0);
    drop(log);
    view.pd.log.complete(&view.backend.pd_log, 0, through)?;
    view.pd.resume();
    view.select_pd(21, cx);
    Ok(())
}

pub(super) fn populate(view: &mut Desktop, cx: &mut Context<Desktop>) -> gpui::Result<()> {
    view.connection.devices.push(device());
    view.connection.generation = Some(1);
    view.connection.temp_on = true;
    view.visible = true;
    view.prefs.values["recordingTempSpool"] = false.into();
    view.prefs.values["tempSource"] = "device".into();
    view.prefs.values["sampleRate"] = 10.into();
    view.prefs.values["showDpDn"] = true.into();
    view.prefs.values["showCc"] = true.into();
    view.data.source.devices = "POWER-Z KM003C".into();
    for i in 0..=12000 {
        view.data.push(measurement(i));
    }
    for (at, label) in [
        (1200, "9 V"),
        (3500, "12 V"),
        (6000, "15 V"),
        (8500, "3.2 A"),
    ] {
        view.data.markers_mut().insert(at, label.into());
    }
    view.live = Some(view.data.at(view.data.len() - 1).values);
    view.recording = true;
    negotiations(view, cx)?;
    view.populate_protocol(cx)
}
