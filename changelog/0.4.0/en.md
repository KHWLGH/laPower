# 0.4.0 - 2026-12-27

## Desktop Interface & Interactions

- Migrated Monitor, PD Analysis, Protocol Control, and Settings to a native **Rust + GPUI** desktop window, replacing the legacy WebView/Tauri stack and JavaScript build chain for faster cold starts, lower memory usage, and zero browser runtime overhead.
- Introduced a calm neutral light and graphite visual system with restrained engineering-blue accents and official Microsoft Fluent 20 Regular icons; trimmed top/bottom chrome height (+10.6% usable chart area) and upgraded the live readout cards with 48-column pure-quad mini sparklines and calibrated level bars with average tick marks.
- Replaced modal-style flyouts (`Display`, `Export CSV`, `Auto pause`, `Temperature service`, `Markers`, `Device info`, `PD options`, `Number`, `Font`) with frameless anchored dropdown popovers that apply changes immediately and support arrow-key / Enter / Esc navigation and draggable scrollbars; added a 24-color palette and gradient curve shading in `Display`, plus sliders and direct numeric input for background opacity, blur, and UI scale.
- Overhauled chart interaction and hover behavior: added a 3 px pan drag threshold so single clicks never pause or freeze live recording, aligned overview timeline behavior with 2 px edge snapping, locked the mouse-following crosshair HUD to screen pointer coordinates without drifting as live data scrolls, eliminated hover layout stutter via a dedicated `CrosshairCache`, and enforced minimum physical Y-axis spans to prevent unloaded micro-noise from collapsing ticks into overlapping scientific notation.
- Preserved all four interface languages, existing user settings, and backward-compatible CSV / PD capture imports; fixed reactive tooltips on stateful buttons, single native caption tooltips and white-on-red close glyphs on Windows, and macOS low-scale traffic-light inset floors.

## USB-PD Analysis & Protocol Control

- Restored the faithful 3-tier color-coded horizontal table layout for USB-PD packet details: Cyan frame words (`SOP*` / `Msg Header` / `Ext Header` / `Data Object 0..N`) → Blue message header table (with semantic `Source` / `Sink` / `Cable Plug` role cell highlighting) → Green data object bit-field tables, with smooth horizontal/vertical scrolling and hover tooltips showing full field names, bit ranges, and raw hex values.
- Aligned Protocol Detection with the multi-column card matrix layout, added live scanning status with an inline `Cancel` action and disabled-reason tooltips, and aligned 5 V verification tolerance to USB-PD `vSafe5V` `±500 mV` (`max(200 mV, 3%)` for other voltages).
- Widened the `entry list` idle timeout to `45 s` and added graceful fallback probing of remaining protocols plus independent PD PDO discovery when firmware omits the trailing `done` marker; deduplicated repeated command-history replies and reset scroll position to the top when entries arrive or filters change.

## Acquisition Stability & Performance

- Samples are committed in order to chunked columnar storage on the Rust consumer before acknowledging delivery; auto pause and recording limits stop recording at the exact trigger sample while remaining frames in the batch still update live previews. Fixed POWER-Z KM003C 1000 Hz `AdcQueue` `QueueClock` USB jitter, `seal_boundary` recording/rate-switch stability, and multi-packet `ADC_QUEUE_ATTR` accumulation.
- Rebuilt storage and rendering hot paths for 400k–3.6M points and 1000 Hz live recording: 4-level `Peaks` mipmap (`16384 → 2048 → 256 → 32`), `O(1)` immutable snapshot cloning, 117× smaller tail copy-on-write copies, async background overview rasterization, sub-pixel full-view live-recording pacing, zero-allocation CSV timestamp formatting, quiet 3 s high-rate (`≥ 200 Hz`) recovery spooling (with immediate flush on pause/disconnect/exit), and buffered `Preferences::save()`.

## Build & Tooling

- Windows x64 builds with Rust GNU, Zig CC/RC, and Direct3D 11 native rendering; retired the legacy WebView, Node.js, and npm toolchain.
- Standardized local workflows on `cargo run --locked`, `cargo xtask check`, `cargo xtask dist`, `cargo xtask showcase` (native four-language light/dark UI and report screenshots), and paired `cargo xtask bench` / `window --rapid` / `startup` benchmarks. See the [Development guide](../../docs/en/DEVELOPMENT.md) and [Performance benchmarks](../../docs/en/PERFORMANCE.md).
