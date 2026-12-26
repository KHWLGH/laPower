**English** | [简体中文](../PERFORMANCE.md)

← Back to [README](../../README.md)

# Performance benchmarks and limits

- [Reproducing a run](#reproducing-a-run)
- [CPU and data integrity](#cpu-and-data-integrity)
- [Native window and startup](#native-window-and-startup)
- [Same-host GPUI comparison](#same-host-gpui-comparison)
- [Historical memory and report measurements](#historical-memory-and-report-measurements)
- [Measurement and hardware limits](#measurement-and-hardware-limits)

## Reproducing a run

Install the dependencies in the [development guide](DEVELOPMENT.md). On Windows x64, run `. ./scripts/windows.ps1` in PowerShell 7 to select Rust GNU and Zig CC. Run the commands sequentially from the repository root. Keep the desktop unlocked and the window visible. Avoid other builds and workloads during timing.

```sh
cargo xtask bench --verify-baseline
cargo xtask bench --output bench/results/reference.json
cargo xtask bench --compare bench/results/reference.json
cargo xtask window --rapid --output bench/results/window-1.json
cargo xtask window --rapid --append
cargo xtask startup --runs 10
cargo bench --locked -p lapower --bench stream
```

- `cargo xtask check` includes the deterministic `--verify-baseline` check for data and baseline structure. CI runs this check. Time the CPU, native window, startup and Criterion workloads locally.
- Save `reference.json` before the change, then run `--compare` on the modified version. Use separate reference and output paths. `xtask` saves reports in `bench/results/` by default. Reports record the environment, Rust version, commit, worktree state and file hashes. Source fingerprints must match before and after measurement. Set a different `--output` path for each window run.
- `stream` measures synthetic HID decoding, channel batching, sample selection and PD parsing. Run `cargo test --locked -p lapower --lib -- --ignored --nocapture --test-threads=1` for channel throughput and batch sizes. Delivering 200,000 points took 58.91 ms in the channel-only test.

## CPU and data integrity

The [original baseline](../../bench/baselines/core.json) fixes the `witrn-f64-v1` seed, sizes, input hashes, repetitions and ten historical metrics. The [reference output](../../bench/baselines/recording-golden.json) comes from the JavaScript implementation at `22dbc30`. It contains energy, capacity, range statistics, vertex counts and geometry hashes. `bench/gpui.rs` regenerates the inputs in Rust and checks stored bit patterns for time, wall clock, segment and eight signals, including NaNs, signed zeros and spikes. It verifies minimum, maximum, sum and count for four signals, plus source indices, values and gap positions for eight curves.

Each size runs three passes in release mode, with five warmups and 20 timed calls per pass. The runner takes the 10th and 19th sorted samples, then the median of each statistic across passes. Append covers the eight signal columns. Time-domain projection uses an existing extrema index to generate vertices for 1,200 columns. The historical full bucket rebuild and cached geometry lookup remain separate metrics.

### Results after cleanup

Measurements on December 26, 2026 used Windows x64 10.0.26300, a Core Ultra 9 285H, 32 GB RAM and an Intel Arc 140T with driver 32.0.101.9261. The toolchain was Rust 1.100.1 for `x86_64-pc-windows-gnu`, Zig 0.17.1 and cargo-zigbuild 0.25.1. The CPU, window and startup reports below share `sourceSha256` prefix `d063405b3e43`.

The first report gives P50 / P95 in milliseconds. All 15 P50s were lower than the [same-host JS reference](#same-host-gpui-comparison). The rightmost column divides the original JS P50 by the current P50 at one million points.

| Operation | 10k | 100k | 1M | Speedup at 1M |
| --- | ---: | ---: | ---: | ---: |
| Eight-column append | 0.0535 / 0.1629 | 1.6348 / 2.5338 | 8.6888 / 9.8070 | 6.95× |
| Integration without segments | 0.0108 / 0.0110 | 0.1013 / 0.1079 | 1.2436 / 1.5100 | 3.04× |
| Integration with segments | 0.0130 / 0.0143 | 0.1367 / 0.1500 | 1.5319 / 1.6221 | 3.05× |
| Range statistics | 0.0386 / 0.0415 | 0.4051 / 0.4178 | 4.3071 / 4.9995 | 4.13× |
| Time-domain projection | 0.4578 / 0.5098 | 1.0014 / 1.0472 | 5.3244 / 6.0817 | 1.99× |

A second measurement of the same source gave one-million-point P50s of 8.7507, 1.2636, 1.5933, 4.3416 and 5.3306 ms in table order. `--compare` checked repeatability against the first native report. Eight metrics qualified for comparison. Seven short or noisy metrics were reported separately. No metric exceeded the threshold in all three passes.

Comparison requires matching host descriptors, Rust versions, numerical reference commits, input hashes and metric sets. Both measurements must have P50 ≥ 0.2 ms and P95 / P50 ≤ 1.5. Each pass needs at least four qualifying metrics. The runner divides each P50 ratio by the smallest ratio to correct for common drift. A stable metric triggers a regression when its adjusted ratio exceeds 1.15 in all three passes.

`Recording` stores 2,048 points per page. A constant column allocates its array on the first change. Dense pages write directly to eight columns. Index blocks span 32 and 256 points. The one-million-point fixture reserved 87,784,704 bytes in column and index buffers. `recordingBytes` counts these buffers. Process memory, GPU memory and export snapshots require separate measurements. See [Recording and charts](ARCHITECTURE.md#recording-and-charts) for snapshots, statistics and gaps.

## Native window and startup

The release GPUI window used a 1520 × 920 viewport with eight curves, 18% fill on the first four, and render scales of 1× and 1.5× at a system scale of 2×. Each ordinary scenario ran twice with 40 inputs at a target interval of 22 ms. Rapid wheel sent 96 inputs targeting 120 Hz. `inputP95` covers event dispatch through the end of the window paint callback, including layout, rasterization and texture submission. `dispatchLagP95` measures dispatch delay relative to schedule. `drawGapP95` measures intervals between paints with a changed view range.

Each value is the median `inputP95` in milliseconds for a given scenario and run index over three full passes. Slashes separate successive runs. All 28 medians and all 84 individual observations were below the corresponding historical Edge results in the next section. The highest individual P95 was 6.87 ms. An earlier build during cleanup (`4926fec3ca08`) had five individual P95s at or above the reference, peaking at 19.30 ms. All 28 of its medians were lower.

| Samples and scale | Wheel zoom | Timeline drag | Recording wheel (fixed data) | Rapid wheel |
| --- | ---: | ---: | ---: | ---: |
| 200k, 1× | 2.42 / 2.68 | 4.56 / 4.17 | 3.14 / 2.94 | 3.01 |
| 200k, 1.5× | 3.20 / 3.29 | 4.76 / 5.04 | 3.56 / 3.58 | 3.60 |
| 3.6M, 1× | 3.44 / 3.39 | 4.91 / 5.47 | 3.51 / 3.31 | 3.39 |
| 3.6M, 1.5× | 3.64 / 3.27 | 5.80 / 6.68 | 3.59 / 3.52 | 4.08 |

Ordinary runs recorded 40/40 view changes and rapid runs recorded 96/96. Ordinary draw gap P95 ranged from 30.97 to 33.74 ms. Five of 72 ordinary runs exceeded the 33 ms observation target. Rapid dispatch lag P95 was 11.57–12.66 ms and the rapid draw gap P95 was 15.34–16.29 ms. Including the 180 ms post-gesture wait, ordinary runs took 1065.31–1078.63 ms and rapid runs took 981.24–998.45 ms.

In a separate `--append` pass, a worker sent 20 simulated samples every 20 ms to the production consumer. The eight recording-wheel cases added 1,060 points each. The runner checked every ACK, final point counts, zoom anchors and final ranges. At 3.6M points and 1.5×, the two P95s were 3.66 / 3.42 ms. Live plot follow, overview anchoring, frozen history and full-range reset all passed. The legacy append run stopped at `plot-live-wheel` when it observed `frozen` while expecting `follow`. Only the native run produced complete append timings.

`startup` launches a debug build with a fresh profile per run. `appReady` marks the later of device enumeration and the initial window’s next-frame callback. All ten launches reached that stage. The first took 226 ms. The remaining nine had a P50 of 214 ms and a range of 206–227 ms. Device enumeration completed last in each run. Use `--exe-b PATH --runs 20` to alternate launch order with another instrumented debug executable, excluding the first launch of each. Driver, cache and device state affect these results. The original paired test follows.

### Repeat after test file cleanup

Changing how the report tests manage temporary files gave a source hash prefix of `ef89c7f9d3f2`. The two release executables differed only in the PE timestamp. Another `--compare` passed with one-million-point P50s of 9.0514, 1.2973, 1.6844, 4.6901 and 5.7553 ms in table order. Each of the eight append cases added 1,060 points. At 3.6M and 1.5×, P95s were 3.54 / 3.71 ms. A second batch of ten launches had a P50 of 193 ms after dropping the first launch.

## Same-host GPUI comparison

The paired measurements below were taken on December 26, 2026 on the same host before removal of the previous frontend. To rerun the original paired scripts, use the development and performance guides from a separate checkout of `22dbc30`. The previous frontend used Node 24.18.0 and headless Edge 159.0.4402.78.

### CPU and correctness

The original runner sent the same fixture bytes to a release Rust executable. Arrows show the original JS and initial GPUI P50s in milliseconds, using the median of three passes. All 15 P50s and P95s fell in that comparison. The P50 speedup ranged from 2.16× to 4.15× at one million points. The two historical columns come from the original baseline.

| Operation | 10k | 100k | 1M | Historical 100k | Historical 1M |
| --- | ---: | ---: | ---: | ---: | ---: |
| Eight-column append | 0.5777 → 0.1717 | 5.6947 → 1.7780 | 60.4220 → 16.6236 | 6.1314 | 55.4958 |
| Integration without segments | 0.0355 → 0.0106 | 0.3731 → 0.1090 | 3.7819 → 1.2685 | 0.2612 | 2.9095 |
| Integration with segments | 0.0447 → 0.0136 | 0.4522 → 0.1295 | 4.6652 → 1.5064 | 0.3305 | 3.8436 |
| Range statistics | 0.1701 → 0.0430 | 1.7890 → 0.3907 | 17.7760 → 4.2862 | — | — |
| Time-domain projection | 1.2660 → 0.4773 | 2.6101 → 1.0233 | 10.6165 → 4.9245 | — | — |

### Paired window and startup results

The original chart timer measured chart request through uPlot draw completion. Both ran with the same viewport, channels, fill and input cadence. Arrows give the three-pass median `inputP95` in milliseconds from Edge to the initial GPUI build.

| Samples and scale | Wheel zoom | Timeline drag | Recording wheel (fixed data) | Rapid wheel |
| --- | ---: | ---: | ---: | ---: |
| 200k, 1× | 4.50 / 4.10 → 2.51 / 2.43 | 7.20 / 6.80 → 4.45 / 3.17 | 4.10 / 4.00 → 2.94 / 3.08 | 4.10 → 2.81 |
| 200k, 1.5× | 7.30 / 6.60 → 3.21 / 3.53 | 10.30 / 9.70 → 4.52 / 4.46 | 6.60 / 6.70 → 3.34 / 3.32 | 7.90 → 2.99 |
| 3.6M, 1× | 4.60 / 4.60 → 3.26 / 3.03 | 13.10 / 14.20 → 5.23 / 5.06 | 4.70 / 4.50 → 3.27 / 2.86 | 4.20 → 3.37 |
| 3.6M, 1.5× | 7.60 / 6.80 → 3.79 / 3.29 | 17.40 / 16.70 → 5.51 / 6.41 | 6.90 / 6.60 → 3.41 / 3.63 | 7.00 → 3.89 |

Rapid wheel recorded 83–96 changed ranges in Edge and 96 in GPUI. GPUI timer dispatch lag P95 was 11.25–15.34 ms and rapid draw gap P95 was 16.02–18.24 ms. The separate native append run added 1,060 points per case. At 3.6M samples and 1.5× the two P95s were 3.55 / 3.11 ms.

One debug executable alternated the previous frontend and GPUI over 20 launches. Excluding the first launch of each, GPUI was faster in all nine pairs. The previous frontend had a P50 of 671 ms and GPUI had a P50 of 181 ms. One legacy launch took 6,570 ms. Host probe P95 / P50 was 1.17.

## Historical memory and report measurements

These tables record earlier optimizations of the previous frontend. Isolated Node processes on Windows used a fixed 1 ms interval, five segments, no temperature and varying signals. Each run retained an export snapshot before appending 4,097 more points. Buffer sizes counted unique `ArrayBuffer` instances. RSS was sampled after each chunk.

| Scenario | Raw points | Column-buffer saving | Before / after peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| Continuous append | 1,000,000 | 24.5% | 150.0 / 127.0 |
| Streaming CSV import | 1,000,000 | 24.5% | 255.3 / 230.8 |
| Continuous append | 5,000,000 | 24.9% | 523.8 / 409.0 |
| Streaming CSV import | 5,000,000 | 24.9% | 747.4 / 595.2 |

Per-column SHA-256 hashes matched. Clearing and running garbage collection returned the data buffers to their initial level across three replacements. The figures cover only the measured process.

The previous report builder ran three times on November 10, 2026 under Windows / Node 24.18.0 using a 1 ms interval, no temperature, one segment, 256 buckets and a 1 ms simulated event timer.

| Samples | Previous synchronous block | Longest async compute slice | Async elapsed time, including yields | Event callbacks per run |
| --- | ---: | ---: | ---: | ---: |
| 1,000,000 | 83.6–113.8 ms | 2.03–2.44 ms | 1.08–1.74 s | 78–119 |
| 5,000,000 | 488.5–510.0 ms | 2.46–4.53 ms | 6.00–6.03 s | 410–423 |

The builder yielded with `setTimeout(0)`. Maximum event callback gaps ranged from 16.4 to 18.4 ms.

## Measurement and hardware limits

- Fix build mode, host, window size, DPI, channel count, sample rate, distribution and fill percentages. Record the initial and refined frames, draw time and longest stall for recording, warm pause, cold pause and sustained interaction. Local targets are a frame interval P95 ≤ 33 ms and interaction P95 ≤ 50 ms. Rapid alternation across eight channels needs separate testing.
- Window timing ends at the application paint callback. Measure physical input, display presentation, theme and DPI combinations separately. Record the target input cadence and actual display refresh rate independently.
- For hardware acceptance, keep the desktop unlocked and the application visible in the foreground. Use a supported meter to record continuously for at least five minutes each at 100 and 1,000 samples/s. Check the observed rate, raw count, sequence gaps, final samples and input latency. Record resumed sessions and incomplete signals separately. See [Testing and regression boundaries](DEVELOPMENT.md#testing-and-regression-boundaries).
