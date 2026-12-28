**English** | [简体中文](../DEVELOPMENT.md)

← Back to [README](../../README.md)

# Development and build

- [Requirements](#requirements)
- [Build and run](#build-and-run)
- [Release process](#release-process)
- [Quality checks](#quality-checks)
- [Testing and regression boundaries](#testing-and-regression-boundaries)
- [Language selection](#language-selection)
- [Dictionary maintenance and translation checks](#dictionary-maintenance-and-translation-checks)
- [Development showcase](#development-showcase)
- [Performance measurements](#performance-measurements)
- [CI gates](#ci-gates)
- [Building on Linux](#building-on-linux)
- [Building on macOS](#building-on-macos)
- [External temperature service](#external-temperature-service)
- [Contributing](#contributing)

## Requirements

Install Git, rustup, stable Rust with rustfmt and Clippy, and the platform tools below. The desktop app uses GPUI 0.3.0 with dependencies pinned in `Cargo.lock`. All three protocol crates inherit `rust-version = "1.85"` from the workspace root `Cargo.toml`. Windows 10/11 x64 uses PowerShell 7, Rust GNU, Zig and Direct3D 11. Linux needs X11 or Wayland and a graphics driver. macOS builds use Xcode and Command Line Tools.

## Build and run

Run commands from the repository root. On Linux, install the [system dependencies](#building-on-linux) first.

```bash
git clone https://github.com/KHWLGH/laPower.git
cd laPower
```

### Windows x64 builds with Zig

Put Zig 0.17.1 and cargo-zigbuild 0.25.1 on PATH. Install the GNU Rust host toolchain once, then run the second line in each new PowerShell session.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component clippy,rustfmt
. ./scripts/windows.ps1
```

`scripts/windows.ps1` builds local adapters with `zig cc`. Zig handles C/C++ compilation and Rust linking. `zig rc` compiles Windows resources, and the system D3DCompiler_47 compiles GPUI shaders. The adapters and Zig caches default to `target/`. For a single invocation, use `./scripts/windows.ps1 run --locked` or `./scripts/windows.ps1 xtask check`.

After platform setup, use these Cargo commands on all three systems.

```bash
cargo fetch --locked
cargo run --locked
cargo build --locked --release -p lapower
cargo xtask --help
```

`app/src/desktop/mod.rs` creates the native window. `app/build.rs` generates the icon table. Cargo embeds translations, defaults, icons and notices at compile time. For isolated runs set `LAPOWER_PROFILE_DIR`. Settings and backgrounds go in `data/` and recovery files in `cache/` under that directory.

`cargo xtask dist` builds the release executable and native packages for the host in `dist/packages/`. Windows packaging also needs WiX 3.14 (`candle.exe`, `light.exe`, WixUIExtension) and NSIS 3 (`makensis.exe`) on PATH.

### Cleanup levels

Run `./scripts/clean.ps1` in PowerShell 7. The default `temp` level removes `output/` and `bench/results/`. `-Level incremental` also removes debug and release incremental caches under `target/`, including cross-target builds. `-Level build` removes the default set plus `target/` and `dist/`. Close related processes and preview the selected level first.

```powershell
./scripts/clean.ps1 -Level build -DryRun
./scripts/clean.ps1 -Level build
```

The script checks every destination, parent link or junction, and the Git index before deleting. It waits for completion and reports errors. An external `CARGO_TARGET_DIR`, global dependency caches, app recovery data and tracked files are outside the cleanup scope.

### Runtime component list

After changing runtime dependencies, bundled assets or licensing inputs, regenerate and commit `assets/third-party-components.json` and `assets/legal-notices.json`. About reads full notices on demand.

```bash
cargo xtask components
cargo xtask components --check
```

The audit uses `--locked --offline` with Cargo metadata and the union of normal dependency trees for four targets. It excludes workspace members, dev and build dependencies, and procedural macros. Texts come from project licenses, cached Cargo sources and pinned [supplemental materials](../../licenses/README.md). For a source archive, install the toolchain and system dependencies and use `cargo fetch --locked` to obtain all target sources. See [COPYRIGHT](../../COPYRIGHT) for project and upstream attribution.

## Release process

During development, update `changelog/unreleased/zh-CN.md` only. Before releasing, consolidate user-facing Simplified Chinese notes and prepare/proofread `en.md` (item-by-item parity is not required; never use translation APIs).

```bash
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD --dry-run
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD
cargo xtask release notes
cargo xtask showcase --output docs/screenshots
```

Replace the placeholders with the release version and date and review the preview first. Both drafts must have body text and the destination must be new. `prepare` archives the notes in `changelog/<version>/`, updates the workspace version, lockfile and `CHANGELOG.md`, writes `dist/release-notes.md` and resets the drafts. `release notes` regenerates release text from the archived entries.

### Refresh documentation screenshots before release

Archive the release notes and synchronize the version before running the screenshot command above. Review 36 images, including all 16 combinations of two languages (English and Simplified Chinese), two themes and Monitor, PD Analysis, Protocol Control and Settings. The other 20 cover detection (4) and report styles (16). Check text, themes, title bars, cropping, charts and version. Update both READMEs and run `cargo xtask check` before committing the release changes.

### Documentation maintenance

README, User guide, Development and build, Architecture, Performance, protocol-crate READMEs, and changelogs are all maintained bilingually in English and Simplified Chinese (v0.2.2 and earlier keep Simplified Chinese only). The desktop UI continues to maintain all four languages (English, Simplified Chinese, Traditional Chinese, and Japanese). Documents link to their own language where available. Do not add translation hashes or doc-only CI jobs.

### Changelog links

Release notes live in `changelog/<version>/`; `CHANGELOG.md` is an index preserving original heading anchors. Resolve relative links from the note file (e.g., `../../docs/en/USAGE.md`); GitHub Release rendering pins them to the release tag.

### Setting the version separately

`cargo xtask version` verifies and prints the current version. `cargo xtask version X.Y.Z` updates the root `Cargo.toml` and local package versions in `Cargo.lock`. Members inherit `version.workspace = true`.

### Manual builds and initial acceptance

Trigger **Actions → CI → Run workflow** on any branch or tag to run checks and package all four targets without creating or publishing a Release:

| Platform | Runner | Rust target | Installers |
| --- | --- | --- | --- |
| Windows x64 | `windows-2022` | `x86_64-pc-windows-gnu` | MSI, NSIS EXE (`_setup`), Portable ZIP |
| Linux x64 | `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | DEB, RPM, AppImage |
| macOS Intel | `macos-26-intel` | `x86_64-apple-darwin` | DMG |
| macOS Apple Silicon | `macos-26` | `aarch64-apple-darwin` | DMG |

After all four builds succeed, `cargo xtask release verify` checks the exact names and versions of the eight nonempty packages and writes `SHA256SUMS`. Run `sha256sum -c SHA256SUMS` in the downloaded `release-packages` directory. Extract the portable ZIP and run `laPower.exe`. It uses the regular user data directories. Verify Windows, both Mac architectures and Linux with udev rules on real machines.

### Automatic release on a version tag

Push a matching `vX.Y.Z` tag only when publishing. CI serializes runs for each ref. After validation, the release job uses `GITHUB_TOKEN` to create a draft, upload the eight packages and checksums, and verify remote state, sizes and SHA-256 before making the release public. Failed uploads leave a draft. Retries handle only a draft with the same tag and expected assets. Windows packages are unsigned, macOS uses ad-hoc signing and Linux device permissions are configured separately.

## Quality checks

```bash
cargo test --locked -p lapower-core
cargo test --locked -p lapower --lib
cargo test --locked -p xtask
cargo xtask check
```

`cargo xtask check` runs formatting, workspace Clippy (`--all-targets --all-features -- -D warnings`), workspace tests with default features, version and offline notice checks, and deterministic benchmark verification. It stops on the first failure.

When touching feature gates in `usbpd-parser` or `witrn-hid`, also run the CI non-default feature matrix:

```bash
for combo in \
  "-p usbpd-parser --no-default-features" \
  "-p usbpd-parser --no-default-features --features serde" \
  "-p usbpd-parser --no-default-features --features vendor-ids" \
  "-p usbpd-parser --all-features" \
  "-p witrn-hid --no-default-features" \
  "-p witrn-hid --all-features"; do
  cargo clippy --locked $combo --all-targets -- -D warnings && cargo test --locked $combo
done
```

## Testing and regression boundaries

- Ordinary feature additions/removals/renames and UI layout, style, wording, or option changes do not require new regression tests.
- Add tests only for data loss/corruption, protocol compatibility, crashes/deadlocks, security boundaries, release-build invariants, or confirmed high-impact regressions.
- Extend existing core test files rather than creating new test files, design docs, or CI jobs per small feature.
- Run performance measurements, native GUI checks and real-device endurance tests manually as needed.

## Language selection

In **Settings → Appearance & language → Language**, select Follow system, 简体中文, 繁體中文, English, or 日本語. Changes apply immediately and persist while preserving connections, recordings, chart windows, filters, and selected messages (resetting settings restores automatic selection).

Linux reads the first non-empty variable in `LC_ALL → LC_MESSAGES → LANG`; Windows/macOS query the native system locale, with English as the GPUI fallback. Script tags `Hans` / `Hant` take precedence over region codes; otherwise `CN`/`SG` and bare `zh` map to Simplified Chinese, `TW`/`HK`/`MO` to Traditional Chinese, `ja` to Japanese, and everything else (including `C`/`POSIX`) to English (normalizing case, underscores, encodings, and modifiers; manual choice overrides auto-detection).

```bash
LANG=en_US.UTF-8 ./laPower.AppImage
LC_ALL=ja_JP.UTF-8 ./laPower.AppImage
env -u LC_ALL LC_MESSAGES=zh_TW.UTF-8 LANG=en_US.UTF-8 ./laPower.AppImage
```

## Dictionary maintenance and translation checks

Keep semantic keys and placeholders aligned in `assets/locales/{en,zh-CN,zh-TW,ja}.json`. `Preferences::t` and `Desktop::t` fall back to English. `AppError` carries `code`, `params` and optional `detail`. Retain diagnostics when translating errors, and preserve standard PD names, raw responses, units and file fields.

## Development showcase

`tools/showcase/` uses an isolated temporary profile, 120 seconds of synthetic data, raw PD frames and a protocol detection fixture. `cargo xtask showcase` enables the `showcase` feature for the example, defaults to `zh-CN` and `en`, and writes to `output/showcase/<language>/` (`--language` still accepts all four UI languages on demand). Windows reads back a hidden Direct3D 11 window. Linux and macOS render offscreen with GPUI. The logical viewport is 1280 × 800 and the PNG dimensions reflect the scale factor. Reports use the application's renderers.

```bash
cargo xtask showcase
cargo xtask showcase --language zh-CN,en --theme light,dark --page record,pd,trigger,detection,settings
cargo xtask showcase --language zh-TW,ja --theme light,dark --page record,pd,trigger,detection,settings
cargo xtask showcase --page report-image,report-long,report-video,protocol-report --output output/reports
```

Combine comma-separated filters as needed. The default run generates Simplified Chinese and English documentation screenshots; pass `--language zh-TW,ja` when verifying all four UI languages. Check both themes, compact 900 × 600 layout, scaling, selected PD messages and protocol state. Verify native dialogs, IME, locale detection and device access on each target platform.

## Performance measurements

CPU, native window and startup measurements default to `bench/results/`. Retain a same-host reference before measuring your change. `--append` replays simulated input and checks consumption ACKs. See [Performance and limits](PERFORMANCE.md) for methodology and historical results.

```bash
cargo xtask bench --verify-baseline
cargo xtask bench --output bench/results/reference.json
cargo xtask bench --compare bench/results/reference.json
cargo xtask window --rapid
cargo xtask window --rapid --append
cargo xtask startup --runs 10
cargo bench --locked -p lapower --bench stream
```

## CI gates

In the [CI workflow](../../.github/workflows/ci.yml), `validate` runs the core checks on Linux, `desktop` tests Windows and macOS, and `crate-features` tests protocol feature combinations. Manual runs and version-tag pushes trigger `package` and `package-summary`. Only version-tag pushes trigger `release`.

## Building on Linux

Debian and Ubuntu use the following build dependencies. Native file dialogs use the desktop's XDG portal.

```bash
sudo apt-get update
sudo apt-get install -y build-essential cmake pkg-config libudev-dev libfontconfig1-dev \
  libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libvulkan1
cargo run --locked
```

Packaging also requires `desktop-file-utils`, `dpkg-dev`, `rpm` and `appimagetool`. CI pins appimagetool 1.9.1 and type2-runtime 20251108 and supplies the verified runtime through `APPIMAGETOOL_RUNTIME_FILE`.

### udev rules (required)

On Debian/Ubuntu, create `/etc/udev/rules.d/99-lapower.rules` to grant active local desktop sessions access to WITRN HID and POWER-Z Bulk/CDC interfaces:

```udev
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0716", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0063", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0061", TAG+="uaccess"
SUBSYSTEM=="tty", ATTRS{idVendor}=="5fc9", TAG+="uaccess"
```

Run `sudo udevadm control --reload-rules`, replug the meter, then launch the app. Non-`systemd-logind` or headless setups should use their distribution's device-access group rules.

## Building on macOS

Install Xcode and Command Line Tools and run `cargo run --locked`. `cargo xtask dist` targets macOS 12.0, verifies the Mach-O architecture, deployment target, app metadata and ad-hoc signature, and checks the DMG. Test compatibility on Intel and Apple Silicon Macs, including macOS 12.

## External temperature service

laPower supports **the meter's internal sensor** or **an external TCP temperature server** (WITRN reads HID reports; POWER-Z reads ADC snapshots).

### Selecting a source

Open the arrow beside `Temperature service` in the `Monitor` command bar:

| Field | Description | Default |
| --- | --- | --- |
| `Source` | `Device` = meter sensor; `External` = TCP server | `External` |
| `IP` | Server address (external only) | `127.0.0.1` |
| `Port` | Server port (external only) | `1573` |

Connect/disconnect via the main `Temperature service` button; **source selection locks while connected**. `Device` resets automatically when the meter disconnects (cleared by the frontend on meter disconnect), whereas `External` TCP remains independent. Connected temperatures populate the reading card, fourth Y axis, and CSV `Temp(°C)` column.

### Protocol and examples

Minimal plain-text TCP protocol (laPower connects as client; no handshake or heartbeat; one Celsius decimal value per `\n`-terminated line, e.g., `25.125\n`):

- **5-second connect timeout** (tries IPv4 before IPv6).
- **Flexible interval**: 250 ms read-timeout loop waits indefinitely between values; preserves partial lines across TCP packets, discards lines over 256 bytes through the next newline, and disconnects on server EOF.

Two dependency-free Python examples ship in [`temperature-example/network_server.py`](../../temperature-example/network_server.py) and [`temperature-example/network_client.py`](../../temperature-example/network_client.py):

```bash
python temperature-example/network_server.py
```

Minimal custom server (bind `0.0.0.0` for remote hosts):

```python
import socket

server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("0.0.0.0", 1573))
server.listen(1)

conn, addr = server.accept()
while True:
    temperature = read_your_sensor()      # returns a float
    conn.sendall(f"{temperature}\n".encode())
```

### Troubleshooting

- **Connection timeout**: check IP, port, `0.0.0.0` binding on remote hosts, and firewall rules.
- **Connected but shows `—`**: send bare decimal numbers plus LF/CRLF only (no units or JSON wrappers).
- **Erratic jumps**: verify every value ends with a newline so lines stay under 256 bytes.
- **Locked `Source` selector**: disconnect via the `Temperature service` main button first.

## Contributing

1. Fork the repository and create a branch.
2. Run core quality checks (`cargo xtask check`) after making changes.
3. Follow rustfmt and keep data processing and protocol libraries independent of GPUI.
4. Verify HID/Bulk byte layouts and ranges against hardware samples before adding devices or firmware, and follow [Testing and regression boundaries](#testing-and-regression-boundaries).
