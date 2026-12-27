**English** | [简体中文](../PERFORMANCE.md)

← Back to [README](../../README.md)

# Performance benchmarks and limits

- [Legacy JS vs 0.4.0 Comparison](#legacy-js-vs-040-comparison)
- [0.4.0 Verified Results](#040-verified-results)
- [Benchmark Suite and Reproducing a Run](#benchmark-suite-and-reproducing-a-run)
- [Measurement and Hardware Limits](#measurement-and-hardware-limits)
- [Historical Baselines](#historical-baselines)

## Legacy JS vs 0.4.0 Comparison

The table below summarizes same-host Windows x64 benchmarks comparing the legacy WebView/JS implementation (`22dbc30`) with the current `0.4.0` native build (Rust + GPUI) across core CPU, interactive window, startup and memory footprint (full breakdowns and sources follow below):

| Category / Metric | Legacy JS (`22dbc30`) | Current 0.4.0 (Rust + GPUI) | Delta / Speedup |
| --- | --- | --- | --- |
| **Core CPU** (1M pts, P50): Eight-column append | `85.40 ms` | `9.54 ms` | **8.95× (-88.8%)** |
| **Core CPU** (1M pts, P50): Integration without segments | `5.29 ms` | `1.31 ms` | **4.04× (-75.2%)** |
| **Core CPU** (1M pts, P50): Integration with segments | `6.87 ms` | `1.69 ms` | **4.06× (-75.4%)** |
| **Core CPU** (1M pts, P50): Range statistics | `27.87 ms` | `4.50 ms` | **6.19× (-83.8%)** |
| **Core CPU** (1M pts, P50): Time-domain projection | `20.60 ms` | `6.12 ms` | **3.37× (-70.3%)** |
| **Interactive window**: 28-scenario `inputP95` median | Edge + uPlot paired baseline | Paired GPUI (27/28 medians faster) | **2.30× (-56.5%)** |
| **Interactive window**: 3.6M 1.5× wheel zoom (`inputP95`) | `9.30 / 9.80 ms` | `4.03 / 5.52 ms` (final `3a6572b` wheel #1: `2.86 ms`) | **2.31× / 1.78×** paired (final #1 **-20.1%** vs pre-VSync) |
| **Interactive window**: 3.6M 1.5× timeline drag | `34.10 / 41.40 ms` (`inputP95`) | `6.68 ms` paired (`b1309d5`); final `3a6572b` VSync-locked `drawP95 4.20 / 4.14 ms` | **5.11× (-80.4%)** paired; zero unpresented drag frames |
| **Interactive window**: Visited changed windows / pass (target `1,344`) | `1,309–1,311 / 1,344` | **`1,344 / 1,344`** | **100%**, zero dropped input windows |
| **Interactive window**: Live-append (`--append`, 3.6M 1.5×) | Aborted at `plot-live-wheel` (`frozen != follow`) | **16/16** live checks pass, `3.83 / 4.42 ms` (`8,500` pts, 100% ACK) | Full live verification pass |
| **Startup**: Debug `appReady` P50 (first launch excluded) | `671 ms` (tail `6,570 ms`) | **`173 ms`** (range `166–234 ms`) | **3.88× (-74.2%)** |
| **Memory**: 1M-point data footprint | `127.0–150.0 MiB` Node RSS (+ WebView2 multi-process overhead) | **`83.62 MiB`** (`87,681,472 B` columnar+index buffers, single native process) | Compact buffers, no WebView2 multi-process overhead |

**Methodology and scope notes**:
- **Host environment**: Windows x64 10.0.26300, Core Ultra 9 285H, 32 GB RAM, Intel Arc 140T (driver 32.0.101.9261), 200% HiDPI, AC power; toolchain Rust 1.100.1 (`x86_64-pc-windows-gnu`), Zig 0.17.1 and cargo-zigbuild 0.25.1.
- **Paired vs final `0.4.0` figures**: Core CPU, the 28-scenario paired interactive window runs (3+3 alternating ABBAAB passes using Node 24.18.0 + headless Edge 159.0.4402.78 + uPlot for `22dbc30`) and `appReady` P50 come from the `b1309d5` paired runs below and [Historical Baselines](#historical-baselines); note that `0.4.0` renders a **10.6% larger** logical main plot area than the legacy layout (1×: `1046×558 → 1054×613`; 1.5×: `1047.3×561.7 → 1055.3×615.7`). Figures labeled `3a6572b` come from the final 6-strip HiDPI rasterization and pure VSync drag re-runs.
- **Memory accounting distinction**: The legacy `127.0–150.0 MiB` figure is peak RSS of an isolated Node process during continuous 1M-point append (excluding WebView2 renderer/GPU processes), whereas the `0.4.0` `83.62 MiB` (`87,681,472 B`) figure counts `recordingBytes` (column + four-level extrema index buffers only, excluding process working set and GPU memory); do not treat them as an apples-to-apples process RSS ratio.
- **Platform coverage**: All measurements on this page were collected on Windows x64; macOS and Linux are not covered.

## 0.4.0 Verified Results

All results below were measured on December 27, 2026 on the Windows x64 host above on AC power (98% charge).

### Core CPU and Recording Storage (`b1309d5`)

Native `cargo xtask bench` ran back-to-back against a separate `22dbc30` JS checkout (`bench/core.mjs` + `bench/gpui.mjs` range statistics/projection) with identical input hashes, segment hashes and per-channel vertex counts; `--compare` passed. Values are three-pass P50 medians in ms (arrows point from paired JS to the first native run):

| Operation | 10k (JS → Rust) | 100k (JS → Rust) | 1M (JS → Rust) | Speedup at 1M | 1M warm run #2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Eight-column append | 0.7264 → 0.0512 | 8.7126 → 2.1353 | 85.4030 → 9.5428 | 8.95× | 14.9103 ms (5.73×) |
| Integration without segments | 0.0376 → 0.0108 | 0.4981 → 0.1089 | 5.2894 → 1.3107 | 4.04× | 2.0312 ms (2.60×) |
| Integration with segments | 0.0479 → 0.0127 | 0.6278 → 0.1363 | 6.8739 → 1.6941 | 4.06× | 2.4806 ms (2.77×) |
| Range statistics | 0.2364 → 0.0376 | 2.5843 → 0.3990 | 27.8667 → 4.5033 | 6.19× | 5.5751 ms (5.00×) |
| Time-domain projection | 1.9905 → 0.4654 | 5.8395 → 1.1823 | 20.6043 → 6.1224 | 3.37× | 8.5030 ms (2.42×) |

In `0.4.0`, `Recording` stores 2,048 points per completed page and 32 points per tail chunk, lazily allocates constant columns on first change, and maintains a four-level `Peaks` extrema mipmap across 32, 256, 2,048 and 16,384 points. The one-million-point fixture reserved `recordingBytes = 87,681,472` bytes (**83.62 MiB**, 103 KB less than the earlier two-level `87,784,704` bytes); process working set, GPU memory and export snapshots require separate measurements. See [Recording and charts](ARCHITECTURE.md#recording-and-charts).

### Interactive Window and Final Drag Pacing (`b1309d5` / `3a6572b`)

**1. Same-host `b1309d5` vs legacy Edge (`22dbc30`) pairing (3+3 alternating ABBAAB, 84 pairs)**: three-pass `inputP95` medians in ms (slashes separate successive runs; arrows point from Edge to GPUI):

| Samples and scale | Wheel zoom (#0 / #1) | Timeline drag (#0 / #1) | Recording wheel (#0 / #1) | Rapid wheel (120 Hz) |
| --- | ---: | ---: | ---: | ---: |
| 200k, 1× | 7.30 / 5.60 → 2.76 / 2.62 | 18.30 / 11.70 → 3.98 / 3.44 | 7.00 / 6.60 → 3.50 / 3.64 | 7.70 → 3.50 |
| 200k, 1.5× | 11.70 / 10.90 → 3.96 / 4.06 | 19.60 / 21.00 → 4.93 / 5.81 | 10.60 / 10.80 → 10.00 / 4.51 | 11.30 → 4.03 |
| 3.6M, 1× | 7.90 / 6.20 → 5.42 / 3.20 | 21.10 / 28.00 → 5.07 / 5.77 | 7.10 / 6.80 → 3.26 / 2.97 | 8.40 → 4.68 |
| 3.6M, 1.5× | 9.30 / 9.80 → 4.03 / 5.52 | 34.10 / 41.40 → 6.68 / 17.68 | 10.10 / 11.30 → 9.18 / 5.49 | 11.70 → 21.26* |

- **Summary and outlier disclosure**: GPUI beat Edge in **27/28** scenario medians (74/84 individual pairs) with a median reduction of **56.5% (2.30×)**, peaking at **80.4% (5.11×, `34.10 → 6.68 ms`)** on 3.6M 1.5× timeline drag #0. `*` 3.6M 1.5× rapid wheel recorded `[44.52, 3.98, 21.26]` ms due to transient host DWM/GPU contention on passes 1 and 3 (`3.15 ms` uncontended), while worst-case single-run P95 across all 84 runs remained lower in GPUI (`44.52` vs `49.70 ms`). Visited view changes were **`1,344/1,344`** in all three GPUI passes versus **`1,311 / 1,310 / 1,309`** in Edge; ordinary runs exceeding `drawGapP95 > 33 ms` were `44/72` for GPUI versus `65/72` for Edge.

**2. Final `0.4.0` VSync drag pacing & 6-strip HiDPI rasterization (`3a6572b`)**: after switching continuous drags to pure VSync-driven `cx.notify()` (zero unpresented `window.draw` calls), throttling drag-time snapshot refreshes to 80 ms, adding `SkinKey`/`SidebarView` caching and frozen gesture overview textures, and scaling `recording/plot.rs` to 6 parallel strips with active-channel fill pruning (`--verify-baseline` passed):

| Check (`3a6572b` final) | Before → Final | Delta / Verification |
| --- | --- | --- |
| 200% HiDPI `Painter::render` (3.6M drag, 1.26M visible) | `1054×613`: `1.36 → 0.88 ms`; `2108×1226`: `3.77 → 2.58 ms`; `2560×1440`: `5.34 → 4.01 ms` | **-35.3% / -31.6% / -24.9%** |
| `window --rapid` 28-scenario overview | Median `drawP95`: `2.90 → 2.83 ms`; `rasterP95`: `1.92 → 1.81 ms` | 28/28 pass, `1,344/1,344` windows, zero spikes |
| `window --rapid` 3.6M 1.5× drag #0/#1 & wheel #1 | Drag `drawP95`: `4.70/4.51 → 4.20/4.14 ms` (`inputP95 7.66–9.19 ms`); wheel #1 `inputP95`: `3.58 → 2.86 ms` | Drag draw **-10.6% / -8.2%** (120 Hz VSync 1:1 present); wheel **-20.1%** |
| `window --rapid --append` (3.6M 1.5× live append) | Recording wheel `inputP95`: `3.83 / 4.42 ms`; overall worst `11.73 ms` | 28/28 cases + **16/16** live checks pass, `8,500` pts 100% ACK, `1,343/1,344` windows |

*Note: legacy `22dbc30` aborted `--append` at `plot-live-wheel` (observed `frozen`, expected `follow`), so only native live-append timings are reported.*

### Startup, Stream Throughput and Hardware Telemetry

| Item | Scope and conditions | Measured result |
| --- | --- | --- |
| Debug startup (`startup --runs 10`) | Fresh profile per run, first launch excluded (`b1309d5`) | `appReady` P50 **`173 ms`** (range `166–234 ms`, **3.88×** faster than legacy `671 ms`) |
| Stream channel throughput (ignored test) | 200,000 synthetic points, channel delivery only | **`58.91 ms`** |
| Preferences write amplification (`Preferences::save`) | Before vs after `BufWriter` on identical pause/rate-switch sequence | Write syscalls **`2,626 → 12`** (**218.8×** fewer, 1 `WriteFile`/save) |
| Headed real-hardware GUI (POWER-Z KM003C FW 2.0.7) | 200% HiDPI, 450k → 463k pts at 1,000 Hz live append | Total CPU **`1.39%`**, `WM_NULL` round-trip P50 **`362 µs`** (P95 `952 µs`, 0 hung probes) |
| Sidebar hover sweeps & recovery spool | Rapid card sweeps during 458k live append; 3 s quiet spool | Hover CPU **`1.62%`** (P50 `320 µs`, max `4.01 ms`); spool ~`142–188 KB/s` (`1.0–1.3` ops/s) |

*Real-hardware telemetry above was recorded on `b1309d5`; interactive physical high-polling mouse drags on final `3a6572b` as well as macOS/Linux benchmarks are not covered by this automated suite.*

## Benchmark Suite and Reproducing a Run

Install the dependencies in the [development guide](DEVELOPMENT.md). On Windows x64, run `. ./scripts/windows.ps1` in PowerShell 7 (Rust GNU and Zig CC). Keep the desktop unlocked and the window visible, and avoid concurrent builds or background load during timing:

```sh
cargo xtask bench --verify-baseline
cargo xtask bench --output bench/results/reference.json
cargo xtask bench --compare bench/results/reference.json
cargo xtask window --rapid --output bench/results/window-1.json
cargo xtask window --rapid --append
cargo xtask startup --runs 10
cargo bench --locked -p lapower --bench stream
```

- **Data integrity and `--compare` rules**: The [original baseline](../../bench/baselines/core.json) fixes the `witrn-f64-v1` seed, sizes and input hashes, and the [reference output](../../bench/baselines/recording-golden.json) comes from `22dbc30` JS; `bench/gpui.rs` verifies time, wall clock, segment and eight signal bit patterns (including NaNs, signed zeros and spikes) alongside four-channel statistics and eight-curve gap positions. CI runs the deterministic `--verify-baseline` check via `cargo xtask check`. CPU runs take 3 passes × (5 warmups + 20 timed calls), selecting the 10th/19th sorted values as P50/P95 and taking the median across passes. `--compare` requires matching host, Rust version, commit, hashes and metrics, with `P50 ≥ 0.2 ms`, `P95 / P50 ≤ 1.5` and ≥ 4 qualifying metrics per pass; it corrects common drift by the pass minimum P50 ratio and flags a regression only when adjusted ratios exceed `1.15` in all three passes.
- **Window, stream and startup metrics**: `window --rapid` uses a `1520 × 920` viewport, eight curves, 18% fill on the first four, and 1× / 1.5× render scales at 2× OS scale; ordinary runs send 40 inputs at 22 ms and rapid wheel sends 96 inputs at 120 Hz; `--append` pushes 20 samples every 20 ms through the production consumer and checks all ACKs, counts and zoom anchors. Metric definitions:
  - `inputP95`: event dispatch through completion of the window paint callback (under `0.4.0` VSync-paced drags, includes DWM VSync alignment wait).
  - `drawP95`: layout, paint and texture upload time inside the frame callback (excluding pre-VSync input wait).
  - `rasterP95`: curve and gradient-fill rasterization time within paint.
  - `dispatchLagP95` / `drawGapP95`: input dispatch lag relative to schedule / interval between consecutive paints with a changed view range.
  - `startup` launches a debug build with a fresh profile per run and records `appReady` as the later of device enumeration and the initial window next-frame callback (`--exe-b PATH --runs 20` alternates A/B launches, dropping each first launch). `stream` benchmarks HID decoding, batching, sample selection and PD parsing; `cargo test --locked -p lapower --lib -- --ignored --nocapture --test-threads=1` reports channel throughput and batch shapes.

## Measurement and Hardware Limits

- Fix build mode, host, window size, DPI, channel count, sample rate, distribution and fill percentages. Record the initial and refined frames, draw time and longest stall for recording, warm pause, cold pause and sustained interaction. Local targets are a frame interval P95 ≤ 33 ms and interaction P95 ≤ 50 ms. Rapid alternation across eight channels needs separate testing.
- Window timing ends at the application paint callback. Measure physical input, display presentation, theme and DPI combinations separately. Record the target input cadence and actual display refresh rate independently.
- For hardware acceptance, keep the desktop unlocked and the application visible in the foreground. Use a supported meter to record continuously for at least five minutes each at 100 and 1,000 samples/s. Check the observed rate, raw count, sequence gaps, final samples and input latency. Record resumed sessions and incomplete signals separately. See [Testing and regression boundaries](DEVELOPMENT.md#testing-and-regression-boundaries).

## Historical Baselines

The records below preserve the legacy `22dbc30` same-host baseline references cited in the top comparison table (intermediate pre-`0.4.0` dev-log runs—`d063405b3e43`, `ef89c7f9d3f2`, `86a29c0b8a5b` battery/AC and the Nov 2026 Node `setTimeout(0)` report-builder table—remain in git history at `f5acfde`):

- **Dec 26, 2026 initial GPUI vs `22dbc30` pairing (Node 24.18.0 + headless Edge 159.0.4402.78)**: Alternating 20 debug launches (excluding each first launch) showed GPUI faster in all 9 pairs, with legacy WebView `appReady` P50 at **`671 ms`** (**`6,570 ms`** tail, host probe P95/P50 `1.17`) versus initial GPUI at `181 ms`; in the same run, 1M CPU P50s (append / unsegmented integration / segmented integration / range stats / projection) dropped from JS `60.42 / 3.78 / 4.67 / 17.78 / 10.62 ms` to initial GPUI `16.62 / 1.27 / 1.51 / 4.29 / 4.92 ms` (2.16–4.15×).
- **Legacy Node process memory baseline (isolated Windows Node process, 1 ms interval, 5 segments, no temperature, retaining an export snapshot before appending 4,097 points)**:

| Legacy scenario | Raw points | Column-buffer saving | Before / after peak RSS (MiB, Node process only) |
| --- | ---: | ---: | ---: |
| Continuous append | 1,000,000 | 24.5% | 150.0 / 127.0 |
| Streaming CSV import | 1,000,000 | 24.5% | 255.3 / 230.8 |
| Continuous append | 5,000,000 | 24.9% | 523.8 / 409.0 |
| Streaming CSV import | 5,000,000 | 24.9% | 747.4 / 595.2 |
