// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Rust-side hot-path benchmarks. `cargo bench -p lapower`.
//!
//! Measure HID decode, the bounded native channel, window selection and PD metadata.
//! The PD fixtures must produce a valid source capabilities tree before timing starts.

use criterion::{black_box, criterion_group, criterion_main, BenchmarkId, Criterion};
use lapower_lib::stream::{self, sample_at, Outgoing, Sample};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use witrn_hid::{decode_pd_report, Parser};

/// A synthetic WITRN general report using the offsets in witrn_hid::general.
fn general_report() -> [u8; witrn_hid::REPORT_LEN] {
    let mut report = [0; witrn_hid::REPORT_LEN];
    report[0] = 0xff;
    report[30..34].copy_from_slice(&2.7_f32.to_le_bytes());
    report[34..38].copy_from_slice(&2.0_f32.to_le_bytes());
    report[42..46].copy_from_slice(&26.0_f32.to_le_bytes());
    report[46..50].copy_from_slice(&5.0_f32.to_le_bytes());
    report[50..54].copy_from_slice(&1.0_f32.to_le_bytes());
    report
}

fn samples(n: usize) -> Vec<Sample> {
    (0..n as u64)
        .map(|i| sample_at(i * 10_000, ((i % 7) as f32 - 3.0) * 0.5))
        .collect()
}

fn decode_floor(c: &mut Criterion) {
    let report = general_report();
    let sample = witrn_hid::decode_general_sample(&report).unwrap();
    assert_eq!((sample.voltage, sample.current, sample.power), (5., 1., 5.));
    assert_eq!(
        (sample.dp, sample.dn, sample.temperature),
        (2.7, 2., Some(26.))
    );
    let mut g = c.benchmark_group("decode");
    g.bench_function("general_sample", |b| {
        b.iter(|| witrn_hid::decode_general_sample(black_box(&report)).unwrap())
    });
    g.finish();
}

fn native_batches(c: &mut Criterion) {
    let mut group = c.benchmark_group("native_channel");
    for n in [1, 8, 32, stream::BATCH_POINTS] {
        let batch = samples(n);
        group.throughput(criterion::Throughput::Elements(n as u64));
        group.bench_with_input(BenchmarkId::from_parameter(n), &batch, |b, samples| {
            b.iter(|| {
                let (tx, rx) = mpsc::sync_channel(stream::BATCH_POINTS + 1);
                for sample in samples {
                    tx.send(Outgoing::Sample(sample.clone())).unwrap();
                }
                tx.send(Outgoing::End(stream::End {
                    generation: 1,
                    last_seq: n as u64,
                    error: None,
                }))
                .unwrap();
                drop(tx);
                let mut delivered = 0;
                stream::emit_loop(
                    rx,
                    || std::time::Duration::from_millis(stream::batch_window_ms(10)),
                    |batch, _, _| {
                        delivered += black_box(batch).len();
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(delivered, n);
            });
        });
    }
    group.finish();
}

fn selection_churn(c: &mut Criterion) {
    let mut g = c.benchmark_group("selection");
    g.bench_function("offer_select_retain", |b| {
        let produced = Arc::new(AtomicU64::new(0));
        b.iter_batched(
            || {
                (
                    stream::Selection::new(stream::SELECTED_CAP, Arc::clone(&produced)),
                    Vec::new(),
                )
            },
            |(mut selection, mut drained)| {
                let (tx, rx) = mpsc::sync_channel(stream::CHANNEL_CAP);
                for i in 0..64u64 {
                    // Two offers per window exercise the window averaging, which decides what
                    // actually reaches the channel.
                    selection.offer(sample_at(i * 10_000, 1.0));
                    selection.offer(sample_at(i * 10_000 + 5_000, -4.0));
                    selection.select().unwrap();
                }
                selection.drain(&tx).unwrap();
                drop(tx);
                drained.extend(rx);
                black_box((
                    drained.len(),
                    selection.seq,
                    produced.load(Ordering::Acquire),
                ))
            },
            criterion::BatchSize::SmallInput,
        )
    });
    g.finish();
}

/// The same Source_Capabilities and GoodCRC payloads as the capture tests.
const PD_SOURCE_CAPS: &[u8] = &[0xA1, 0x11, 0x2C, 0x91, 0x01, 0x08];
const PD_GOOD_CRC: &[u8] = &[0x41, 0x00];

fn pd_frame(payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; 64];
    frame[0] = 0xFE;
    frame[1] = payload.len() as u8 + 1;
    frame[2] = 0xE0; // SOP1
    frame[3..3 + payload.len()].copy_from_slice(payload);
    frame
}

/// The cost of turning one PD report into the tree the UI shows, and serializing it for export.
/// Deliberately *not* a gate: PD is event-driven, not 100 Hz. It exists so that a change to
/// `Value::Str` / `Value::List` / raw-bit handling cannot land without anyone noticing the slope.
fn pd_metadata_tree_build(c: &mut Criterion) {
    let caps = pd_frame(PD_SOURCE_CAPS);
    let goodcrc = pd_frame(PD_GOOD_CRC);
    // 前提本身要被检查一次，否则这条 bench 可能在计时一条 CRC 拒绝路径而没人知道。
    // 真建出树来的证据：Capabilities 的序列化结果必须显著大于 GoodCRC 那种单对象帧。
    let mut probe = Parser::new();
    let caps_bytes = serde_json::to_vec(
        &decode_pd_report(&mut probe, &caps).expect("known-good CAPABILITIES frame"),
    );
    let good_bytes = serde_json::to_vec(
        &decode_pd_report(&mut probe, &goodcrc).expect("known-good GoodCRC frame"),
    );
    assert!(
        caps_bytes.expect("caps serializes").len()
            > good_bytes.expect("goodcrc serializes").len() * 2,
        "PD 前提变了：Source_Capabilities 没有比 GoodCRC 建出更大的树，这条 bench 测的东西不可信"
    );
    let mut g = c.benchmark_group("pd_metadata_tree_build");
    for (name, payload) in [("source_caps", &caps), ("good_crc", &goodcrc)] {
        g.bench_with_input(BenchmarkId::from_parameter(name), payload, |b, frame| {
            let mut parser = Parser::new();
            b.iter(|| {
                let meta =
                    decode_pd_report(&mut parser, black_box(frame)).expect("known-good frame");
                black_box(serde_json::to_vec(&meta).expect("metadata serializes"))
            })
        });
    }
    g.finish();
}

criterion_group!(
    benches,
    decode_floor,
    native_batches,
    selection_churn,
    pd_metadata_tree_build
);
criterion_main!(benches);
