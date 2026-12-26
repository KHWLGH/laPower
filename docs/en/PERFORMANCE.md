**English** | [简体中文](../PERFORMANCE.md)

← Back to [README](../../README.md)

# Performance benchmarks and limits

The desktop app defaults to GPUI. This page compares it with the earlier frontend on the same host and retains the WebView storage, Worker, Canvas and packaging measurements for reproduction.

- [Measurement scope](#measurement-scope)
- [Same-host GPUI comparison](#same-host-gpui-comparison)
- [Frontend distribution](#frontend-distribution)
- [Storage and data integrity](#storage-and-data-integrity)
- [Report preparation and bounded recovery](#report-preparation-and-bounded-recovery)
- [Dense chart display budget](#dense-chart-display-budget)
- [Demand-driven scheduling and cache reuse](#demand-driven-scheduling-and-cache-reuse)
- [Measurement and hardware limits](#measurement-and-hardware-limits)
- [Startup measurement limitations](#startup-measurement-limitations)
- [CI and manual verification](#ci-and-manual-verification)

## Measurement scope

| Benchmark | Command | Focus |
| --- | --- | --- |
| GPUI computation | `npm run bench:gpui` | Identical inputs for eight-column append, two integration modes, selected-range statistics and time-domain projection |
| GPUI window | `npm run bench:gpui:window -- --rapid` | Wheel, timeline drag and rapid zoom in the native window. Add `--append` to simulate incoming samples |
| Core algorithms | `node bench/core.mjs` | Columns, bucketing, range statistics, and energy integration |
| Algorithm phase comparison | `node bench/phase2.mjs` | Before/after range statistics and cooperative slices |
| Storage phase comparison | `node bench/phase3.mjs` | Before/after chunked storage, statistics, and integration |
| Long-recording memory | `npm run bench:memory` | Constant-block sharing, streaming CSV import, append snapshots, and buffer release |
| Extrema comparison | `node bench/extrema.mjs` | Per-sample scanning versus extrema indexes |
| Startup | `node bench/startup.mjs` | Native cold-start phases and resource shape |
| Interactive chart zoom | `node bench/chart-zoom.mjs` | Wheel-zoom/pan frame timing and Canvas 2D rendering pipeline |
| Shipped shape | `node bench/packaging.mjs` | `out/` files, blocking resources, and orphan assets |
| Rust benchmarks | `npm run cargo -- bench -p lapower` | Protocol decoding, encoding, and selection |

`bench/core.mjs --compare` runs multi-round comparisons against `bench/baselines/`; `--verify-baseline` runs a single correctness and baseline-schema check without warmup or timing (suitable for CI). Shared-runner durations vary with load and caches and are informational rather than release gates.

## Same-host GPUI comparison

Tests ran on December 26, 2026 on Windows x64 (10.0.26300), Core Ultra 9 285H, 32 GB RAM, Node 24.18.0 and Rust 1.100.1. Windows builds used `x86_64-pc-windows-gnu`, Zig 0.17.1 and cargo-zigbuild 0.25.1. Install the [development dependencies](DEVELOPMENT.md) and run these commands sequentially on the same machine. The scripts write raw samples to `bench/results/`.

```sh
npm run bench:gpui
node bench/chart-zoom.mjs --rapid
npm run bench:gpui:window -- --rapid
npm run bench:gpui:window -- --rapid --append
npm run build
npm run cargo -- build --locked -p lapower --features webview
node bench/startup.mjs --webview-b --runs 20
```

### CPU and correctness

`bench/gpui.mjs` runs the original `bench/core.mjs` and sends the same fixture bytes to a release Rust binary. Pass `--reference` to use a previous same-host JSON result. The runner checks the host, source files and input hashes. Values are the median of three per-pass P50s, each with five warmups and 20 timed calls. Timings cover in-memory computation. The append case measures writing the eight signal columns.

The runner checks stored bits including NaN and negative zero, energy, capacity, min/max/sum/count for four selected signals and every source index and gap flag in eight projected traces. Both time-domain projections start with a built index and generate vertices for 1,200 columns. The historic full bucket rebuild and cached geometry lookup measure different operations. Only matching historical metrics appear in the table.

Each arrow shows same-host P50 in milliseconds from the original JS to GPUI. All 15 P50s and P95s decreased. At one million points the P50 speedup ranged from 2.16× to 4.15×.

| Operation | 10k | 100k | 1M | Historical 100k | Historical 1M |
| --- | ---: | ---: | ---: | ---: | ---: |
| Eight-column append | 0.5777 → 0.1717 | 5.6947 → 1.7780 | 60.4220 → 16.6236 | 6.1314 | 55.4958 |
| Integration without segments | 0.0355 → 0.0106 | 0.3731 → 0.1090 | 3.7819 → 1.2685 | 0.2612 | 2.9095 |
| Integration with segments | 0.0447 → 0.0136 | 0.4522 → 0.1295 | 4.6652 → 1.5064 | 0.3305 | 3.8436 |
| Range statistics | 0.1701 → 0.0430 | 1.7890 → 0.3907 | 17.7760 → 4.2862 | — | — |
| Time-domain projection | 1.2660 → 0.4773 | 2.6101 → 1.0233 | 10.6165 → 4.9245 | — | — |

### Native window and startup

The original `chart-zoom.mjs` ran in headless Edge 159.0.4402.78. The release GPUI window used an Intel Arc 140T (driver 32.0.101.9261) on the same machine. Both used a 1520 × 920 viewport, eight curves and 18% fill on the first four. Each ordinary scenario ran twice with 40 inputs at a target interval of 22 ms. Rapid wheel used 96 inputs targeting 120 Hz.

Each value is the median `inputP95` in ms for the same scenario and run index across three full passes. Slashes give the two runs in order. Arrows go from the original to GPUI. GPUI measured lower in all 28 comparisons in each pass.

| Samples and scale | Wheel zoom | Timeline drag | Recording wheel (fixed data) | Rapid wheel |
| --- | ---: | ---: | ---: | ---: |
| 200k, 1× | 4.50 / 4.10 → 2.51 / 2.43 | 7.20 / 6.80 → 4.45 / 3.17 | 4.10 / 4.00 → 2.94 / 3.08 | 4.10 → 2.81 |
| 200k, 1.5× | 7.30 / 6.60 → 3.21 / 3.53 | 10.30 / 9.70 → 4.52 / 4.46 | 6.60 / 6.70 → 3.34 / 3.32 | 7.90 → 2.99 |
| 3.6M, 1× | 4.60 / 4.60 → 3.26 / 3.03 | 13.10 / 14.20 → 5.23 / 5.06 | 4.70 / 4.50 → 3.27 / 2.86 | 4.20 → 3.37 |
| 3.6M, 1.5× | 7.60 / 6.80 → 3.79 / 3.29 | 17.40 / 16.70 → 5.51 / 6.41 | 6.90 / 6.60 → 3.41 / 3.63 | 7.00 → 3.89 |

The original records chart request to uPlot draw completion. GPUI records event dispatch to the end of the whole window's paint callback, including layout, rasterization and texture submission. The rapid tests recorded 83–96 changed windows per run in Edge and 96 in GPUI. GPUI timer dispatch lag P95 was 11.25–15.34 ms and rapid draw gap P95 was 16.02–18.24 ms. These timings cover application response. Physical display and hardware input latency require separate instrumentation.

In a separate `--append` pass, a worker fed 20 simulated samples every 20 ms to the GPUI consumer. All eight recording wheel cases added 1,060 points each, checking every batch ACK, final count and view range. At 3.6M samples and 1.5×, the two P95 values were 3.55 / 3.11 ms. Checks passed for live plot follow, overview anchoring, a frozen historical range and full-range reset. The original `node bench/chart-zoom.mjs --append --rapid` stopped at the `plot-live-wheel` assertion with `frozen` where it expected `follow`. Only GPUI timings are available for the complete append pass.

Startup alternated launch order within pairs using a single debug executable built with `webview`. All 20 runs reached `appReady`. After excluding the first run of each host, GPUI was faster in all nine pairs. P50 was 671 ms for WebView and 181 ms for GPUI. One WebView run took 6,570 ms. Host probe P95/P50 was 1.17. GPUI waits for both device enumeration and the initial window's next-frame callback. These marks measure application initialization. Physical presentation latency requires a separate measurement.

## Frontend distribution

This section through “Demand-driven scheduling and cache reuse” covers the WebView implementation and historical measurements. See [Architecture](ARCHITECTURE.md#native-gpui-window) for GPUI data consumption, snapshots and rendering.

`npm run build` mirrors `src/` into `out/` and merges stylesheets while preserving native ES Modules. `npm run build:dist` bundles the entry and four Workers (two CSV Workers, PD-export Worker, and range-stats Worker), keeping Worker filenames and removing bundled modules. `node scripts/build-dist.mjs --bundle-js` writes unminified bundles for startup comparisons; typecheck and Node tests run directly against `src/`. `bench/packaging.mjs` verifies during `validate` that:

- Mirrored files in `out/` are tracked, while bundles and the copied About icon come from the build script;
- `.d.ts` files and dotfiles do not enter the shipped set;
- `index.html` contains no inline scripts and all asset references resolve with no tracked orphans.

## Storage and data integrity

### Constant-block sharing and import allocation

Isolated Windows/Node runs comparing previous vs. current source (1 ms fixed cadence, no temperature, 5 segments, varying signal channels, retaining an export snapshot before appending 4097 points; column buffers count unique `ArrayBuffer`s while RSS is sampled peak per chunk):

| Scenario | Raw points | Column-buffer saving | Before / after peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| Continuous append | 1,000,000 | 24.5% | 150.0 / 127.0 |
| Streaming CSV import | 1,000,000 | 24.5% | 255.3 / 230.8 |
| Continuous append | 5,000,000 | 24.9% | 523.8 / 409.0 |
| Streaming CSV import | 5,000,000 | 24.9% | 747.4 / 595.2 |

Per-column SHA-256 hashes matched identically, and clearing + GC returned buffers to baseline across three replacements (full Tauri/WebView2/GPU process trees were not measured).

Chunked columns use **4096-point** chunks: full constant chunks reuse the latest matching constant chunk in that column (`Object.is` preserves signed zero and missing values), append tails own private buffers, historical edits copy per chunk, and Worker transfers deduplicate shared buffers. Per-point `SampleInterval(ms)` drives mixed-rate gap detection; 12 raw columns + auxiliary indexes average ~112 bytes/point (~128 bytes/row in CSV).

Recovery headers synchronize immediately, Rust flushes every second and wakes the frontend, large backfills freeze one snapshot per round, and only clean synchronized endings delete recovery files (also scanning legacy `stem.partial-2.csv`). Large range statistics serialize on one reusable Worker (≤ 4096 rows/copy, interval `max(250 ms, last time × 4)`); PD export batches ≤ 128 messages into ≤ 1 MiB chunks in a Worker while preserving v2/v1 compatibility.

## Report preparation and bounded recovery

Image and video reports share `video-projection.js`'s incremental kernel, stepping up to 4096 samples/marker ops with an ~1.5 ms cooperative yield budget; columns, markers, provenance, and recording state freeze before the first yield with cancellation and shutdown cleanup.

Measured on 2026-11-10 in Windows / Node 24.18.0 (1 ms interval, no temperature, 1 segment, 256 buckets, 1 ms timer simulating pending events across 3 runs):

| Samples | Previous synchronous block | Longest async compute slice | Async elapsed time, including yields | Event callbacks per run |
| --- | ---: | ---: | ---: | ---: |
| 1,000,000 | 83.6–113.8 ms | 2.03–2.44 ms | 1.08–1.74 s | 78–119 |
| 5,000,000 | 488.5–510.0 ms | 2.46–4.53 ms | 6.00–6.03 s | 410–423 |

Without `scheduler.postTask` in Node, the scheduler falls back to `setTimeout(0)` (max callback gap 16.4–18.4 ms), demonstrating ongoing event responsiveness rather than raw speedup; WebView/hardware timings still require native checks.

PD recovery advances a contiguous cursor (≤ 512 messages/page with fixed `throughSeq`) and caches ≤ 8 fetched detail trees; TCP temperature reads 1024-byte chunks into a 256-byte line buffer and discards unterminated oversized lines.

## Dense chart display budget

The main chart projects exact M4 geometry per **X-axis time / device-pixel column** (without power-of-two sample-count rounding), keeping first, last, and earliest min/max source indices in sample order per visible channel (connecting only when all omitted points are finite; cursors always binary-search original samples; hidden channels are masked out).

- **Extrema index and cooperative slices**: `ExactExtremaIndex` uses 256-node pages (24 KiB/page) plus `Float32Array` value envelopes at `level >= 2` to skip random `Float64` source reads on non-winning subtrees while falling back to exact `Float64` on `Float32` ties (25,559,040 B at 3.6M samples; appends never copy old pages). Completed prefixes are reused on shrinking/panning without full scans; recording warms prefixes in 1 ms / ≤ 1024-sample steps, while cold pause reuses coarser degraded recording projections and catches up ≤ 4096 tail points before an atomic upgrade. Indexed projections query ≤ 32 columns/step (raw scans ≤ 4096 points/step), attempting completion in ~4 ms before yielding in ~1.5 ms slices; cancelled windows preserve valid history indexes.
- **Dual-mode pixel budget and raw restoration**: automatic recording and review both start at **1 device pixel/column** (recording adapts only under sustained slow frames across levels 1/2/4 device pixels after two frames > `max(33 ms, idle × 2)` or one > 100 ms, recovering at most once every 5 s after 2 stable seconds with a sample-rate-aware feedback gap limit). Playback and continuous gestures hold **1 device pixel/column** without widening for slow frames or channel count, restoring raw points + clipping neighbors at ≤ 4× device-pixel width (capped at 16,384 points and within vertical-travel budget); the navigator projects by time across 2 CSS pixels/column.
- **Canvas 2D / `OffscreenCanvas` rasterization and shading**: dense main-chart views with opaque strokes and `OffscreenCanvas` scan-convert ordered extrema columns at pixel centers into a transposed `Uint32Array` bitmap (`1,440,000`-pixel gesture cap), clearing prior dirty bounds only, uploading 2D dirty rectangles via `putImageData` / `drawImage`, reusing geometry/RGBA buffers, and using a 3-point affine projection check; analytic column area coverage (`chart-fill.js`) sparsely resets touched row events and composites fills in the same upload pass. Non-`OffscreenCanvas` or translucent paths fall back to Canvas 2D. Shading is governed exclusively by persisted `chartFillEnabled` and per-channel 0–100% opacities without automatic slow-frame suppression.
- **Pacing and telemetry**: draws distinguish `live`, `interaction`, and `maintenance` (1 ms live updates pace between 50–100 ms; interaction cancels pending live timers). `window.__WITRN_PERF__().charts.main.last` exposes `sourcePointCount`, `displayPointCount`, `pixelsPerBucket`, `displayDense`, `fillEnabled`, `recentAppendCount`, `refreshSource`, `refreshIntervalMs`, `drawMs`, `nextFrameDelayMs`, `frameDelayMs`, plus compatibility fields `fillSuppressed: false` and `fillSuppressionReason: null` (512-entry cap).

## Demand-driven scheduling and cache reuse

- **Telemetry and status throttling**: normal operation samples briefly at startup, visibility restore, and post-draw with no idle rAF loop; call `window.__WITRN_PERF_START__()` / `STOP__()` / `RESET__()` for continuous diagnostics. Global status outside Monitor refreshes at most once every 250 ms.
- **Navigator and Worker reuse**: the navigator retains an independent single-channel power extrema index (2,727,936 B at 3.6M samples) surviving resizes; range stats reuse one Worker with ≤ 4096-row (≤ 256 KiB) scratch chunks; recovery checkpoints deduplicate by durable row count and header revision while the IPC emitter blocks when idle.

## Measurement and hardware limits

- Browser scripts share the [headless API](DEVELOPMENT.md#headless-testing-api), while `npm test` covers invariants like `recording-spool`; simulation never replaces same-host comparisons, theme/DPI matrices, or hardware endurance runs.
- Fix build, host, window size, DPI, channel count, rate, distribution, and public percentage fill settings (e.g., `12` for 12%) when benchmarking, separating recording, warm/cold pause, and interaction while logging first frame, refined frame, `draw`, next-rAF delay, and max stall (local observation targets: frame interval p95 ≤ 33 ms, interaction p95 ≤ 50 ms; extreme 8-channel alternating loads can exceed these).
- Hardware acceptance requires unlocked desktop and visibly foregrounded windows recording at 100 and 1000 samples/s for ≥ 5 minutes each while checking rate, sample count, sequence gaps, tail completeness, and interaction latency.

## Startup measurement limitations

`bench/startup.mjs` timings are comparable only within the same batch, build, and host conditions alongside environment probes. Frontend marks track `uiReady`, `listenersReady`, `devicesScanned`, `recoveriesScanned`, and `appReady` (failed recovery scanning does not block `appReady`).

## CI and manual verification

CI `validate` runs deterministic `bench/packaging.mjs` and `bench/core.mjs --verify-baseline`; run algorithm, memory, zoom, and Rust benchmarks locally as needed:

```bash
npm run build
node bench/packaging.mjs
node bench/core.mjs --verify-baseline --output bench/results/verify.json
node bench/core.mjs --compare
npm run bench:memory
node bench/chart-zoom.mjs
node bench/phase2.mjs
node bench/phase3.mjs
node bench/extrema.mjs
node bench/startup.mjs
npm run cargo -- bench -p lapower
```

Physical meter checks are run manually by maintainers outside CI; see [Testing and regression boundaries](DEVELOPMENT.md#testing-and-regression-boundaries) for test rules.
