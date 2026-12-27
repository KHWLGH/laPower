**English** | [简体中文](../PERFORMANCE.md)

← Back to [README](../../README.md)

# Performance benchmarks and limits

- [Legacy JS vs 0.4.0 overview](#legacy-js-vs-040-overview)
- [Reproducing a run](#reproducing-a-run)
- [CPU and data integrity](#cpu-and-data-integrity)
- [Native window and startup](#native-window-and-startup)
- [Same-host GPUI comparison](#same-host-gpui-comparison)
- [Historical memory and report measurements](#historical-memory-and-report-measurements)
- [Measurement and hardware limits](#measurement-and-hardware-limits)

## Legacy JS vs 0.4.0 overview

The table below summarizes same-host Windows x64 benchmarks comparing the legacy WebView/JS implementation (`22dbc30`) with the current `0.4.0` native build (Rust + GPUI) across core CPU, interactive window, startup and memory footprint (see the sections below for full conditions and per-scenario tables):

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
- **Host environment**: Windows x64 10.0.26300, Core Ultra 9 285H, 32 GB RAM, Intel Arc 140T (driver 32.0.101.9261), 200% HiDPI, AC power.
- **Paired vs final `0.4.0` figures**: Core CPU, the 28-scenario paired interactive window runs (3+3 alternating ABBAAB passes using Node 24.18.0 + headless Edge 159.0.4402.78 + uPlot for `22dbc30`) and `appReady` P50 come from [Pre-0.4.0 verification (`b1309d5`)](#pre-040-verification-b1309d5) and [Same-host GPUI comparison](#same-host-gpui-comparison); note that `0.4.0` renders a **10.6% larger** logical main plot area than the legacy layout (1×: `1046×558 → 1054×613`; 1.5×: `1047.3×561.7 → 1055.3×615.7`). Figures labeled `3a6572b`—3.6M 1.5× wheel #1 (`2.86 ms`), VSync-locked drag `drawP95` (`4.20 / 4.14 ms`, with `inputP95 7.66–9.19 ms` reflecting 120 Hz DWM VSync pacing for 1:1 `SwapChain::Present`) and `--append` (`3.83 / 4.42 ms`)—come from the final 6-strip HiDPI rasterization and VSync drag re-runs.
- **Memory accounting distinction**: The legacy `127.0–150.0 MiB` figure is peak RSS of an isolated Node process during continuous 1M-point append (excluding WebView2 renderer/GPU processes), whereas the `0.4.0` `83.62 MiB` (`87,681,472 B`) figure counts `recordingBytes` (column + four-level extrema index buffers only, excluding full process working set and GPU memory). Because the metrics differ, do not treat them as an apples-to-apples process RSS ratio.
- **Platform coverage**: All measurements in this summary and below were collected on Windows x64; macOS and Linux are not covered.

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

`Recording` stores 2,048 points per completed page and 32 points per incremental tail chunk. A constant column allocates its array on the first change. Dense pages write directly to eight columns. The four-level extrema mipmap spans 32, 256, 2,048 and 16,384 points. The one-million-point fixture reserved 87,681,472 bytes in column and index buffers (103 KB less than the earlier two-level 87,784,704 bytes). `recordingBytes` counts these buffers. Process memory, GPU memory and export snapshots require separate measurements. See [Recording and charts](ARCHITECTURE.md#recording-and-charts) for snapshots, statistics and gaps.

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

### Dropdown and gradient rendering measurements

On December 27, 2026, the Windows host above ran on battery with the Balanced power plan. The GPUI source hash began with `86a29c0b8a5b`. The original `node bench/chart-zoom.mjs --rapid` ran in a separate checkout of `22dbc30` using headless Edge 159.0.4402.78. The native command was `cargo xtask window --rapid`. The order was GPUI, Edge, Edge, GPUI, GPUI, Edge. Each pair matched by point count, render scale, scenario and run index. Edge measured chart request through uPlot draw completion. GPUI measured event dispatch through completion of the window paint callback.

Arrows show the median `inputP95` in ms over three passes from Edge to GPUI. GPUI was faster in all 84 individual pairs. The reductions across 28 groups ranged from 62.0% to 93.0%, with a median of 73.5%. Compared directly with the [earlier Edge measurements](#paired-window-and-startup-results), 17 of the 28 current GPUI medians were lower.

| Samples and scale | Wheel zoom | Timeline drag | Recording wheel (fixed data) | Rapid wheel |
| --- | ---: | ---: | ---: | ---: |
| 200k, 1× | 16.70 / 16.30 → 5.14 / 4.76 | 27.10 / 31.40 → 5.69 / 5.96 | 14.70 / 14.90 → 5.43 / 4.97 | 18.00 → 5.04 |
| 200k, 1.5× | 25.60 / 24.10 → 6.76 / 6.59 | 47.00 / 43.10 → 7.66 / 7.93 | 21.90 / 24.90 → 6.44 / 6.74 | 26.10 → 6.87 |
| 3.6M, 1× | 16.30 / 14.70 → 5.90 / 5.56 | 67.80 / 72.60 → 8.68 / 9.48 | 15.80 / 15.80 → 5.58 / 6.00 | 17.30 → 5.05 |
| 3.6M, 1.5× | 29.70 / 24.90 → 7.44 / 6.16 | 153.00 / 116.10 → 10.68 / 12.28 | 24.50 / 25.40 → 6.52 / 6.54 | 27.10 → 6.55 |

GPUI recorded 1,344/1,344 view changes in each pass. Edge recorded 1,280, 1,257 and 1,211. Of 72 ordinary runs, draw gap P95 exceeded the 33 ms observation target in 27 GPUI runs and 67 Edge runs. GPUI rapid wheel draw gap P95 was 18.72–21.59 ms.

Steep strokes now reuse a blend for adjacent pixels with the same underlying color. Against the earlier gradient implementation (`fb3a66a041e4`), all 28 median raster P95s fell, with a median reduction of 16.6%. Median window response P95 fell in 25 groups.

The eight recording scenarios with `--append` added 8,500 points, seven runs of 1,060 and one of 1,080. All 425 batch ACKs, final point counts, zoom anchors and follow modes passed verification. At 3.6M points and 1.5×, response P95 was 7.15 / 6.75 ms. The first of ten isolated debug launches took 474 ms. The other nine had a P50 of 380 ms.

Between two `cargo xtask bench` runs, we ran the original `bench/core.mjs` and used the JS functions in `bench/gpui.mjs` at `22dbc30` for range statistics and time projection. Sample hashes, recording segment hashes and per-channel vertex counts matched at all three sizes. Both native reports beat the new JS measurements on all 15 P50s and P95s. The native `--compare` check passed. At one million points, the first native run showed P50 speedups of 2.05–7.23×. Against the earlier JS data, 14 of 15 P50s were lower. One-million-point projection took 13.65 ms versus the earlier 10.62 ms.

### Repeat on AC power

The same build (`86a29c0b8a5b`), viewport settings and run order were used on AC power. Arrows show the three-pass median `inputP95` in ms for Edge and GPUI. All 28 medians fell, with a median reduction of 56.2%. All 28 were also below the [earlier Edge measurements](#paired-window-and-startup-results), with a median reduction of 45.6%.

| Samples and scale | Wheel zoom | Timeline drag | Recording wheel (fixed data) | Rapid wheel |
| --- | ---: | ---: | ---: | ---: |
| 200k, 1× | 4.50 / 4.20 → 2.10 / 2.30 | 7.30 / 7.40 → 3.30 / 3.01 | 4.50 / 5.30 → 3.24 / 3.20 | 5.60 → 2.93 |
| 200k, 1.5× | 8.00 / 7.00 → 3.56 / 3.56 | 11.80 / 12.40 → 4.47 / 4.40 | 9.80 / 8.80 → 3.72 / 3.51 | 10.00 → 3.86 |
| 3.6M, 1× | 6.10 / 6.10 → 2.86 / 3.33 | 17.10 / 16.60 → 4.74 / 4.76 | 5.90 / 5.40 → 3.26 / 2.99 | 5.70 → 2.94 |
| 3.6M, 1.5× | 9.30 / 9.00 → 4.21 / 3.55 | 24.80 / 23.10 → 5.92 / 5.43 | 8.80 / 9.10 → 3.79 / 3.65 | 9.60 → 4.12 |

GPUI was faster in 83 of 84 individual pairs. The second timeline drag at 3.6M points and 1.5× in the first pass had a response P95 of 33.30 ms for GPUI and 24.60 ms for Edge. GPUI recorded 1,344 view changes in each pass. Edge recorded 1,296, 1,306 and 1,314. Among ordinary runs, 14/72 GPUI and 48/72 Edge draw gap P95s exceeded 33 ms.

The eight recording scenarios added 1,060 points each, with all ACKs, final counts and zoom anchors verified. Response P95 at 3.6M points and 1.5× was 3.26 / 3.74 ms. The first debug launch took 252 ms and the next nine had a P50 of 192 ms. All 15 P50s and P95s in both native CPU reports were below the JS reference values measured between runs. The native `--compare` check passed. At one million points the first native run gave P50s of 8.86, 1.22, 1.56, 4.37 and 5.69 ms for append, the two integrations, range statistics and projection respectively. Speedups over JS ranged from 2.17× to 7.49×.

### Pre-0.4.0 verification (`b1309d5`)

On December 27, 2026, on the same Windows x64 host on AC power (98% charge), native `b1309d5` was paired against a separate checkout of the legacy WebView frontend (`22dbc30`, Node 24.18.0 + headless Edge 159.0.4402.78 + uPlot). Streamlined chrome expanded the logical main plot area by 10.6% over the earlier layout (1×: `1046×558 → 1054×613`; 1.5×: `1047.3×561.7 → 1055.3×615.7`).

- **Core CPU (back-to-back, matching input and segment hashes, `--compare` passed)**: All 15 P50s and P95s beat the paired JS run. At one million points, the first native run recorded P50s of 9.54, 1.31, 1.69, 4.50 and 6.12 ms versus 85.40, 5.29, 6.87, 27.87 and 20.60 ms in JS (**3.37–8.95× faster**; the warm second run remained 2.42–5.73× faster). One-million-point recording buffers totaled `recordingBytes = 87,681,472` bytes (83.62 MiB), compared with 127.0–150.0 MiB RSS for continuous append in the legacy Node measurement below (without external WebView2 multi-process overhead).
- **Interactive window (3+3 paired ABBAAB GPUI/Edge runs, 84 pairs)**: GPUI beat Edge in 27/28 scenario medians and 74/84 individual pairs, with a median `inputP95` reduction of **56.5% (2.30×)** and a peak reduction of **80.4% (5.11×)** on 3.6M 1.5× timeline drag #0 (`34.10 → 6.68 ms`). The single outlier median on 3.6M 1.5× rapid wheel (`[44.52, 3.98, 21.26]` ms) reflected transient host DWM/GPU contention on passes 1 and 3 (3.15 ms uncontended), while worst-case single-run P95 across all 84 runs remained lower in GPUI (44.52 vs 49.70 ms). Visited view changes were **1,344/1,344** in all three GPUI passes versus **1,311 / 1,310 / 1,309** in Edge; ordinary runs exceeding `drawGapP95 > 33 ms` were 44/72 for GPUI versus 65/72 for Edge. `--append` added 1,060 points across all eight recording cases with 16/16 live checks passing (`3.6M 1.5×`: 4.74 / 4.64 ms).
- **Startup (`startup --runs 10`, debug build, first launch excluded)**: `b1309d5` reached `appReady` in a P50 of **173 ms** (range 166–234 ms), **3.88× faster** than the paired legacy WebView P50 of **671 ms** (6,570 ms tail) recorded below.
- **Headed real-hardware GUI telemetry (POWER-Z KM003C FW 2.0.7, 200% HiDPI, Windows x64)**: Live 1,000 Hz appending from 450k to 463k points averaged **1.39%** total CPU with `WM_NULL` message-loop latency P50 **362 µs** (P95 952 µs, 0 hung probes); rapid left-card hover sweeps during 458k live append measured 1.62% CPU (P50 320 µs, max 4.01 ms); the 3 s quiet recovery spool wrote ~142–188 KB/s (1.0–1.3 write ops/s); and wrapping `Preferences::save()` in `BufWriter` cut write syscalls in the same pause/rate-switch sequence from **2,626 to 12** (218.8× reduction, 1 `WriteFile` per save).
- **Drag VSync pacing & 6-strip HiDPI rasterization update (final 0.4.0 pre-release, same Windows x64 host)**:
  - After switching continuous drags to pure VSync-driven `cx.notify()` (zero unpresented `window.draw` calls inside `WM_MOUSEMOVE`), throttling drag-time snapshot refreshes to 80 ms, adding `SkinKey`/`SidebarView` view caching and frozen gesture overview textures, and scaling `recording/plot.rs` to 6 parallel strips with active-channel fill pruning: `--verify-baseline` passed; standalone 200% HiDPI `Painter::render` timings for 3.6M navigator (1.26M visible) fell from `1.36 / 3.77 / 5.34 ms` to **`0.88 / 2.58 / 4.01 ms` (-35.3% / -31.6% / -24.9%)** at `1054×613`, `2108×1226` and `2560×1440`.
  - `window --rapid` passed all 28/28 scenarios with zero spikes (`1,344/1,344` visited windows): 28-scenario medians improved to `drawP95` `2.90 → 2.83 ms` and `rasterP95` `1.92 → 1.81 ms`; 3.6M 1.5× timeline drag #0/#1 `drawP95` dropped to `4.20 / 4.14 ms` (**-10.6% / -8.2%**, with `inputP95` `7.66–9.19 ms` reflecting 120 Hz DWM VSync alignment and 1:1 `SwapChain::Present`); and 3.6M 1.5× wheel #1 `inputP95` fell `3.58 → 2.86 ms` (**-20.1%**). `window --rapid --append` passed all 28/28 scenarios and 16/16 live-mode checks (8,500 appended samples with 100% ACK verification, `1,343/1,344` visited windows, 3.6M 1.5× recording wheel `3.83 / 4.42 ms`, worst `inputP95` `11.73 ms`).

All pre-0.4.0 measurements above were collected on Windows x64; macOS and Linux benchmarks as well as interactive physical high-polling mouse drag sessions on the final build were not covered by this automated suite.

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
