# 0.4.1 - 2026-12-28

## Changed

- Removed the custom background image feature along with its opacity and blur controls. Legacy background keys in existing `settings.json` files remain silently ignored so upgrades continue to load cleanly.
- Consolidated repository documentation (READMEs, guides) and documentation screenshots to Simplified Chinese and English while keeping all four in-app UI languages (`English`, `简体中文`, `繁體中文`, and `日本語`) intact.

## Fixed

- **Video & report export**: Fixed macOS HEVC `hvcC` parameter-set encoding and VideoToolbox sync/property reads, Linux/macOS OpenH264 MP4 keyframe indexing (`stss`), and Windows MOV 64-bit extended box offsets. Fixed line-wrapping overflow on long protocol detection PNG entries (such as EPR PDO lists), fixed report payload handling for non-zero start times, right-endpoint averages, and per-point gaps, added localized invalid-target errors, and added Traditional Chinese/Japanese fallback fonts for portable rendering.
- **Acquisition, recovery & files**: Fixed worker-thread panic recovery that could leave the UI stuck or block reconnect/shutdown, and made external temperature service connects cancellable during app shutdown. Fixed POWER-Z KM003C initial 1000 Hz `AdcQueue` clock anchoring, WITRN HID unplug tail-sample preservation, stale-generation sample-rate guards, and partial-batch consumption accounting. Fixed shutdown waiting for active recovery spools, recovery from corrupted `settings.json` on save, CSV extension handling for filenames containing dots, headerless CSV start times, and out-of-range float parsing in PD capture JSON imports.
- **USB-PD & meter protocols**: Fixed unchunked USB-PD EPR capability decoding, `last_pdo` context preservation, and DRD / PD 2.0 VDO field parsing. Fixed POWER-Z KM003C binary PDO padding and multi-block EPR parsing, EPR voltage trigger requests, multi-packet `PD_PACKET_ATTR` accumulation, serial `vooc`/`mtk` classification, and a UTF-8 boundary panic in text parsing. Fixed WITRN HID device enumeration, short-report handling, and header validation.
- **Desktop UI**: Fixed PD divider numbering and empty-filter state, protocol command-filter lockups after history trimming, and reactive high-voltage / EPR (> 20 V / > 28 V) trigger warnings. Fixed file-dialog cancellation leaving actions locked, sidebar font cache invalidation on UI font changes, scoping `Esc` to the Monitor workspace, and chart drag-gesture state cleanup.
- **Build & packaging**: Hardened path resolution in `scripts/package-linux.sh` and fixed an unused-import warning on macOS builds.
