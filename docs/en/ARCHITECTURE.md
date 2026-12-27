**English** | [简体中文](../ARCHITECTURE.md)

← Back to [README](../../README.md)

# Architecture

This document describes laPower's internal architecture. See the [User guide](USAGE.md) for operation and [Development and build](DEVELOPMENT.md) for building.

- [Repository layout](#repository-layout)
- [Native GPUI window](#native-gpui-window)
- [Acquisition and consumption](#acquisition-and-consumption)
- [Recording and charts](#recording-and-charts)
- [PD analysis and protocol control](#pd-analysis-and-protocol-control)
- [Files and shutdown](#files-and-shutdown)
- [Protocol crates](#protocol-crates)
- [HID report layout](#hid-report-layout)
- [Security boundaries](#security-boundaries)
- [Tests](#tests)

## Repository layout

The six workspace packages share a version and `Cargo.lock`. `app/src/main.rs` starts the desktop app. `core/` handles data and chart algorithms. The three device and protocol crates build independently. `xtask/` provides development, verification and packaging commands.

| Path | Responsibility |
| --- | --- |
| `app/src/desktop/` | Window, theme, input, Monitor, PD Analysis, Protocol Control, Settings and file jobs |
| `app/src/lib.rs` and `stream_commands.rs` | Sessions, connections, recording segments, sampling rates and asynchronous shutdown |
| `app/src/hid_source.rs` and `km003c_session/` | WITRN HID and POWER-Z Bulk sources, device clocks and CDC control |
| `app/src/acquire.rs`, `stream.rs` and `events.rs` | Window selection, backpressure, batch consumption, receipts and UI notifications |
| `app/src/pd_capture.rs` | Message log, contextual decoding, generation-checked paging and streaming imports |
| `core/src/recording.rs` and `recording/` | Paged columns, integrals, statistics, projection, rasterization and CSV |
| `app/src/video_export.rs` and `video_export/` | Measurement and detection images and video reports |
| `assets/` and `app/icons/` | Dictionaries, defaults, license data, UI icons, original app artwork and platform formats |
| `bench/` and `tools/showcase/` | CPU and window benchmarks, historical references and screenshot scenarios |

## Native GPUI window

`desktop/mod.rs` opens a 1280 × 800 window with a 900 × 600 minimum. `shell.rs` and `theme.rs` provide the title bar, command bar, navigation, status bar and themes, `menu.rs` and `dialog.rs` separate anchored dropdown popovers (`popover_frame`) from centered modals, and `scroll.rs` renders vertical, variable-height list and horizontal overlay scrollbars (`scrollbar` / `list_scrollbar` / `h_scrollbar`). Monitor places readings on the left, the main plot on the right and the timeline below it. PD supports stacked and side-by-side panes. Protocol Control keeps command history on the right. Settings uses a section index. `input.rs` maps UTF-8 boundaries to UTF-16 platform selections for IME and clipboard operations.

`Desktop` owns the UI state and accesses workers through `Arc<AppState>`. Device, file and compute jobs run in the background and update entities through GPUI contexts. `SkinKey` caches resolved theme and scale values across frames, and the Monitor sidebar is isolated into `monitor::SidebarView` using `AnyView::cached` (`SidebarKey` plus locale-cached labels) so chart drag, zoom and hover reuse sidebar prepaint/paint without rebuilding readout cards or sparklines. `Preferences` merges `appSettings` in `settings.json` with defaults, preserves unknown fields and migrates old curve offsets, background transparency and recovery preferences. A language change updates dictionaries, menus and presentation. Preference writes use revision numbers, serialize through a `BufWriter` into a temporary file in the same directory, and flush and sync before replacing the destination.

## Acquisition and consumption

```mermaid
flowchart TB
  READER["HID / Bulk reader"] -->|"Selected samples, PD events, end receipt"| QUEUE["Bounded channel · 4096"]
  READER --> LOG["PD log and decoded trees"]
  QUEUE --> EMIT["Batch consumer"]
  EMIT --> FEED["Feed · Capture and Recording"]
  FEED -->|"consumed"| READER
  FEED -->|"Notice and snapshots"| UI["GPUI main thread"]
  LOG -->|"Generation-checked pages"| UI
  UI -->|"Segment and rate barriers"| READER
  READER -.->|"Voltage and PDO caches"| CDC["POWER-Z CDC worker"]
  CDC <-->|"Commands, progress and results"| UI
  TEMP["TCP temperature reader"] --> FEED
  UI -->|"Snapshots"| JOBS["Statistics, file and report jobs"]
```

1. Each connection gets a new `generation`, stop flag, monotonic epoch, wall-clock anchor and sample sequence starting at 1. `HidSource` blocks for one report and drains the host queue. `stamp_drained` reconstructs receive times at the device cadence, bounded by the previous sample and last barrier. POWER-Z uses instantaneous ADC readings or AdcQueue. A queue failure signals a rate fallback. macOS holds an `NSProcessInfo` activity while reading and prevents idle sleep during recording.
2. The reader seals each sampling window. Voltage, current, power and available D+/D− values use the mean. CC, temperature and timestamp use the final frame. When current reverses, the window preserves mean current and power magnitudes alongside signed means. The selection queue and delivery channel each hold 4096 items. Acquisition stops with an error at 8192 unacknowledged samples or on selection queue overflow.
3. `emit_loop` blocks when idle. The first item starts the deadline. A flush occurs at 64 samples or 64 PD events, after `clamp(4 × sampling interval, 8 ms, 50 ms)`, or on the final receipt. `Feed::consume` checks the generation and continuous `seq` under the capture lock. It skips duplicate sequences and fails the session on gaps or invalid segment IDs. It publishes `consumed` and wakes waiters after committing the batch and updating live values.
4. For segment and rate changes the reader drains and seals the old window and returns a `Boundary`. The segment job waits for consumption through `after_seq`. Manual pause includes the tail through the barrier. Automatic pause uses monotonic receive time and current or power magnitudes. A capacity warning appears at 90%. Automatic pause and the capacity limit include the triggering sample, then consume the rest of that segment as live preview through the barrier. Segment zero also updates only the preview.
5. Temperature comes from the meter or an independent TCP session. The TCP worker parses one Celsius reading per line, skips oversized lines over 256 bytes and clears the reading on disconnect. Missing and invalid readings use `NaN`.

## Recording and charts

`Recording` packs completed data into immutable 2048-sample `Block` pages while appending recent samples into 32-point `TailChunk`s before sealing a full page, storing relative time, wall time, eight signals, sample interval, segment ID and optional current magnitude. Constant columns compare `f64` bit patterns and allocate an array on the first change. Snapshots share `Arc<Vec<Arc<Block>>>`, `Arc<Vec<Peaks>>`, `Arc<Vec<Arc<TailChunk>>>` and markers for `O(1)` cloning with copy-on-write on mutation. The capacity estimate uses 112 bytes per point. Integration uses right-endpoint magnitudes and skips segment boundaries, missing values and gaps exceeding `max(2 s, 8 × the current sample interval)`. A selected range starts integration at its own first point.

`recording.rs` and `projection.rs` maintain a four-level `Peaks` mipmap (`16384 → 2048 → 256 → 32` samples, with 32-point validity bitmasks). Dense views traverse whole super-blocks, pages, groups or tiles by time and pixel column, keep the endpoints and earliest minimum and maximum in source order, remove duplicates and break lines across gaps. The cursor, statistics and CSV use raw values.

In `chart/paint.rs` the plot and overview share a snapshot and reuse separate textures. The main plot starts parallel rasterization with the previous bounds via `prepare` alongside GPUI layout, while the overview strip offloads rasterization to the worker pool via `prepare_background` and freezes its cached texture during active gestures (`gesture_domain.is_some()`) so 400k–3.6M live refreshes never block the UI thread or contend with main-plot workers. The painter checks dimensions, time range and curve settings before drawing and rerenders on a mismatch; unzoomed live-recording views apply sub-pixel right-edge pacing (`< 0.25 px` and `< 100 ms` for the main plot; `< 1.0 px` and `< 500 ms` for the overview) while gestures, zoom, pan, pause, resize or trace changes redraw immediately. `recording/plot.rs` scales up to six workers (`MAX_STRIPS = 6`) for disjoint column strips and prunes inactive fill channels (`touched_mask`) during palette blending. GPUI draws ticks, channel-colored 1 px axis spines with inward ticks, markers, handles and the cursor: Y-axes adapt 3–7 divisions to plot height using `NICE_STEPS` and `quantize_range`, apply symmetric padding for Temperature, fold only visible channels in the Voltage group, collapse side gutters dynamically, and enforce `IDLE_AXIS_CEILING` (`[0.05 V, 0.01 A, 0.005 W, 0 °C]`) so unloaded sensor noise never collapses into overflowing scientific-notation labels. Hover locks the crosshair to the screen `pointer` position and reuses shaped rows via `CrosshairCache` to eliminate live drift and hover stutter; Monitor readout cards draw 48-column micro-waveforms with pure pixel-aligned `paint_quad` primitives paced at `≥ 100 ms`.

Continuous mouse dragging (pan, overview handles and sidebar splitter) uses pure VSync-driven `cx.notify()` without unpresented synchronous `window.draw` calls inside `WM_MOUSEMOVE`, preventing Win32 `WM_PAINT` starvation on high-polling mice. Discrete wheel events coalesce within a dispatch, and gesture completion flushes any pending snapshot and refreshes range statistics and follow state. `Feed::dirty` coalesces regular UI snapshots at minimum intervals of 16 ms in Monitor, 80 ms during active drags or on other pages, and 250 ms when hidden (background consumption and ACKs remain unaffected). Pause, end and consumption notifications run independently of that timer.

## PD analysis and protocol control

`PdLog` decodes frames in conversation order. A frame's `seq` is its zero-based index in the decoded log. Dividers, summary-only rows and older entries containing only `meta` occupy timeline rows. The log, queue and display share `Arc<PdEvent>`, including the original bytes. Under pressure the reader holds up to 256 pending notifications. `Notice::Pd` carries a generation and the last captured sequence. Display and export each recover to a fixed endpoint in pages of at most 512 frames. A warning appears at 500,000 messages and capture stops at one million raw frames.

Clear and import both advance the generation. Import streams v1/v2 data into a private log, replays raw frames to reconstruct context and preserves older metadata trees. Only a complete import replaces the log and timeline. The UI ignores stale responses. List pause, filtering and pane arrangement are independent of the capture switch. The packet table virtualizes variable-height multi-line wrapped summaries with `gpui::list(ListState)` (SumTree) and lockstep horizontal scrolling (`h_scroll`) across the sticky header and rows; both the packet list and the three-tier horizontal detail pane provide independent horizontal scrollbars (`h_scrollbar`) and `Shift + Wheel` horizontal scrolling (`shift_scroll_x`).

`km003c_session/trigger_worker.rs` runs protocol requests on the CDC thread. `desktop/protocol/` matches progress and completion by device generation and request ID. History trims and evicts entries to fit a 64,000-byte budget. Selecting history, a detection result or a PDO fills the form. The user sends the request with Trigger.

## Files and shutdown

- `desktop/files.rs` freezes CSV data and the final PD sequence when the user selects the destination. Workers buffer reads and writes and sync temporary files in the target directory before committing. Paired export prepares both files first and reports the first filename if the second commit fails. CSV supports legacy time columns, source metadata, markers, intervals, segments and magnitude fields. Lines are limited to 1 MiB. See [File formats](USAGE.md#file-formats).
- `desktop/reports/` freezes the recording or detection results when the panel opens. Measurement reports use a 256-bucket projection for images and video. Windows uses Direct2D and Media Foundation. Other platforms use tiny-skia and OpenH264, with VideoToolbox also available on macOS. The destination ticket is single-use. A single encoder runs at a time, with temporary files released on failure or cancellation.
- `desktop/files/recovery.rs` exclusively locks a CSV in `recording-recovery/`. Checkpoints run quietly in the background via `work_quiet` (avoiding spurious UI redraws), appending new rows and patching a fixed-width header about every second at ordinary rates and every 3 seconds at high rates (`≥ 200 Hz`), with immediate `force` flushes on pause, disconnect and shutdown. Changes to previous markers or source data require a complete new snapshot before the old file is removed. The scanner recognizes `*.partial.csv` and numbered variants such as `*.partial-2.csv`.
- Shutdown stops the producer asynchronously, then joins the consumer and remaining workers. It checks `End` against the consumed cursor and finishes the last checkpoint. `finish_shutdown` requires all joins to finish, a matching generation and `produced == consumed == last_seq`. Normal cleanup releases the journal after verification. Failures retain recovery data. Explicit retirement requires a stopped, joined session with an end receipt and preserves the actual consumption count.

## Protocol crates

Three workspace crates (`publish = false`, independent of the desktop UI) share `workspace.package.version` under LGPL-3.0-or-later (`usbpd-parser` and `witrn-hid` originate from retired `WITRN-API-RS`, last import `30c4bdb`; see [`COPYRIGHT`](../../COPYRIGHT)).

### `crates/usbpd-parser`

Modular USB-PD decoder (`header`, `data_msg`, `ext_msg`, `pdo`, `rdo`, `vdo`, `crc`, `context`, `render`) covering control/data/extended messages, Hard/Cable Reset, and Structured VDM 2.1 into bit-ranged trees; `vendor-ids` (13,542 USB-IF IDs) and `serde` are enabled by default.

### `crates/witrn-hid`

`device.rs` wraps HID access and `general.rs` decodes `GeneralSample` (`voltage`, `current`, `power = voltage × current`, `dp`/`dn`, `cc1`/`cc2`, `temperature: Option<f32>`, and meter accumulators `ah`/`wh`).

### `crates/km003c`

POWER-Z Interface 0 Vendor Bulk + CDC control: `protocol::auth` (AES-128-ECB), `protocol::queue` (20-byte AdcQueue), `transport::bulk`, `trigger`, and bounded/cancellable `detection` (240/420 s standard/full budgets, immediate 15 s reset and 5 V check on completion or cancellation).

- `TriggerSession::run_with_detection` emits snapshots keyed by device generation and request ID via `Notice::TriggerProgress`; capabilities distinguish PD from UFCS (`NUM`), and `VoltageCache` records acquisition samples for median-of-5 validation (±500 mV for 5 V `vSafe5V`, `max(200 mV, 3%)` for other targets) after 500 ms settling (12 s max).
- List scans enforce a 45 s idle timeout for `entry list` (`IDLE_LIST`) and 90 s for `entry list+` (`IDLE_LIST_PLUS`), falling back gracefully (`entry list+ → entry list → individual probes for remaining protocols`) if `done` is not reported; PD ignores scan-embedded flags/PDOs and runs `reset → entry pd → pd pdo` independently; PD revision prefers complete non-extended `Get_Revision`, then explicit scan PD 3.0/3.1/3.2, then PDO capability floors (PPS ≥ 3.0, EPR ≥ 3.1, SPR AVS ≥ 3.2).

## HID report layout

WITRN reports are fixed **64 bytes** (little-endian), with byte 0 as report type (`0xFF` = measurement):

| Offset | Type | Field | Validation |
| --- | --- | --- | --- |
| 0 | `u8` | Report type, must be `0xFF` | Reject otherwise |
| 14–17 | `f32` | Capacity Ah, meter accumulator | Reject non-finite |
| 18–21 | `f32` | Energy Wh, meter accumulator | Reject non-finite |
| 26–29 | `u32` | Runtime, seconds | — |
| 30–33 | `f32` | D+ voltage | — |
| 34–37 | `f32` | D− voltage | — |
| 42–45 | `f32` | Temperature °C | Outside −40–150 becomes missing |
| 46–49 | `f32` | Bus voltage V | Reject outside 0–60 |
| 50–53 | `f32` | Bus current A | Reject outside −20–20 |
| 55 | `u8` | CC1 voltage (divide by 10) | — |
| 56 | `u8` | CC2 voltage (divide by 10) | — |

Power is computed as `voltage × current`; ±20 A accommodates overshoot, out-of-range temperature degrades to missing rather than dropping frames, and checksum verification is not implemented (verify byte layouts with real hardware before adding models).

## Security boundaries

File access starts with a native picker, an explicit CSV/JSON launch argument or an application directory. Backgrounds accept local PNG, JPEG and WebP files up to 25 MiB with decode limits on dimensions and allocation. Tests can isolate preferences, backgrounds and recovery data with `LAPOWER_PROFILE_DIR`. Dictionaries, icons and legal notices ship in the executable. Users initiate update checks and external temperature connections. `updates.rs` restricts project URLs, release tags and response size.

## Tests

`cargo xtask check` verifies formatting, lint, unit and integration tests, versions, offline notices and numerical references. Tests use the real selection and batching paths, simulated devices, compatibility files and `test/fixtures/pd-summary-golden.json`. `cargo xtask showcase` enables the example fixtures. See [Performance benchmarks and limits](PERFORMANCE.md) for native interaction, same-host comparisons and hardware endurance tests.
