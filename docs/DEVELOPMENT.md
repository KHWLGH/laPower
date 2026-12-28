[English](en/DEVELOPMENT.md) | **简体中文**

← 返回 [README](../README.zh-CN.md)

# 开发与构建

- [环境要求](#环境要求)
- [构建与运行](#构建与运行)
- [发布流程](#发布流程)
- [质量检查](#质量检查)
- [测试与回归边界](#测试与回归边界)
- [语言选择](#语言选择)
- [词典维护与翻译检查](#词典维护与翻译检查)
- [开发展示工具](#开发展示工具)
- [性能测量](#性能测量)
- [CI 门禁](#ci-门禁)
- [Linux 自行编译](#linux-自行编译)
- [macOS 自行编译](#macos-自行编译)
- [外部温度服务](#外部温度服务)
- [参与贡献](#参与贡献)

## 环境要求

应用使用 Rust stable、GPUI 0.3.0 与 `Cargo.lock` 锁定的依赖。安装 Git、rustup、rustfmt 和 Clippy。三个协议库均从工作区根 `Cargo.toml` 继承 `rust-version = "1.85"`。Windows 10/11 x64 使用 PowerShell 7、Rust GNU、Zig 和 Direct3D 11。Linux 需要 X11 或 Wayland 及图形驱动，macOS 需要 Xcode 和 Command Line Tools。

## 构建与运行

以下命令在仓库根目录执行。Linux 先安装下方的[系统依赖](#linux-自行编译)。

```bash
git clone https://github.com/KHWLGH/laPower.git
cd laPower
```

### Windows x64 的 Zig 构建

将 Zig 0.17.1 与 cargo-zigbuild 0.25.1 放入 PATH。首次安装 Rust GNU 主机工具链，每个新 PowerShell 会话再执行第二行。

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component clippy,rustfmt
. ./scripts/windows.ps1
```

`scripts/windows.ps1` 通过 `zig cc` 编译本地适配器，将 C/C++ 编译和 Rust 链接交给 Zig，资源由 `zig rc` 编译。GPUI 的着色器通过系统 D3DCompiler_47 编译。适配器与 Zig 缓存默认写入 `target/`。单次运行可用 `./scripts/windows.ps1 run --locked` 或 `./scripts/windows.ps1 xtask check`。

完成本机环境初始化后，三个系统共用以下 Cargo 入口。

```bash
cargo fetch --locked
cargo run --locked
cargo build --locked --release -p lapower
cargo xtask --help
```

`app/src/desktop/mod.rs` 创建原生窗口，`app/build.rs` 生成图标表。词典、默认设置、图标和许可文本在编译时嵌入。指定 `LAPOWER_PROFILE_DIR` 可将设置和背景隔离到 `data/`，恢复文件放入 `cache/`。

`cargo xtask dist` 构建当前平台发布程序及安装包，输出位于 `dist/packages/`。Windows 打包还需要 PATH 中的 WiX 3.14（`candle.exe`、`light.exe`、WixUIExtension）和 NSIS 3（`makensis.exe`）。

### 分级清理

在 PowerShell 7 中运行 `./scripts/clean.ps1`。默认档 `temp` 清理 `output/` 与 `bench/results/`。`-Level incremental` 额外清理 `target/` 内各平台 debug 和 release 的增量目录。`-Level build` 清理默认档及完整 `target/`、`dist/`。先关闭相关进程，再预览所选档位。

```powershell
./scripts/clean.ps1 -Level build -DryRun
./scripts/clean.ps1 -Level build
```

清理器会检查全部目标、路径中的链接或联接以及 Git 索引，等待删除结束并报告失败。仓库外的自定义 `CARGO_TARGET_DIR`、全局依赖缓存、应用恢复数据和已跟踪文件均在清理范围之外。

### 运行组件清单

修改运行依赖、内置资源或许可材料后，重新生成并提交 `assets/third-party-components.json` 和 `assets/legal-notices.json`。关于页按需读取完整许可。

```bash
cargo xtask components
cargo xtask components --check
```

工具用 `--locked --offline` 查询四个目标的 Cargo metadata 和 normal 依赖树，排除工作区成员、开发依赖、构建依赖和过程宏。全文来自项目许可、本地 Cargo 源码与固定版本的[补充材料](../licenses/README.md)。从源码归档构建时先安装工具链和系统依赖，再用 `cargo fetch --locked` 获取各目标的依赖源码。自有贡献和上游材料的许可范围见 [COPYRIGHT](../COPYRIGHT)。

## 发布流程

日常仅维护 `changelog/unreleased/zh-CN.md`。发布前由开发助手整理合并重复项、编写面向用户的简中说明并生成校对 `en.md`（不要求逐句对应，不使用翻译 API）。

```bash
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD --dry-run
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD
cargo xtask release notes
cargo xtask showcase --output docs/screenshots
```

将占位符替换成版本与日期，先检查预览。`prepare` 要求两种语言的草稿都有正文，且目标归档目录尚未创建。正式执行时归档到 `changelog/<version>/`，更新工作区版本、锁文件和 `CHANGELOG.md`，生成 `dist/release-notes.md` 后重置草稿。`release notes` 可从归档重新生成发布说明。

### 发布前更新文档截图

发布前先归档并同步版本，再执行上方截图命令。完整集合共 36 张，包含中英双语 × 浅深主题 × 监控、PD 分析、协议控制和设置的 16 张必检截图，另有 4 张协议检测和 16 张报告示例。逐张检查语言、主题、标题栏、裁切、图表和版本，同步中英双语 README，运行 `cargo xtask check` 后再提交发布改动。

### 文档维护范围

README、使用指南、本开发指南、技术架构、性能说明、协议库 README 和更新日志均维护中英双语（0.2.2 及以前仅保留简中，不补英文占位页）。应用内界面继续维护中（简/繁）、英、日四语。文档优先链接同语言版本，不增加翻译哈希或文档专用 CI。

### 更新日志链接

版本正文存放于 `changelog/<version>/`，根目录 `CHANGELOG.md` 仅作为版本索引并保留原锚点。正文内部相对链接以文件所在目录为基准（如 `../../docs/USAGE.md`），GitHub Release 渲染时自动固定到对应版本 Tag。

### 单独设置版本

`cargo xtask version` 检查并输出当前版本。`cargo xtask version X.Y.Z` 同步根 `Cargo.toml` 和 `Cargo.lock` 中所有本地包的版本，各成员使用 `version.workspace = true`。

### 手动构建与首次验收

在 GitHub **Actions → CI → Run workflow** 选择分支或 Tag 可手动触发打包（不会创建或公开 Release）：

| 目标 | Runner | Rust target | 安装包 |
| --- | --- | --- | --- |
| Windows x64 | `windows-2022` | `x86_64-pc-windows-gnu` | MSI、NSIS EXE（`_setup`）、便携 ZIP |
| Linux x64 | `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | DEB、RPM、AppImage |
| macOS Intel | `macos-26-intel` | `x86_64-apple-darwin` | DMG |
| macOS Apple Silicon | `macos-26` | `aarch64-apple-darwin` | DMG |

四目标成功后，`cargo xtask release verify` 要求八个非空安装包的文件名与版本完全匹配，并生成 `SHA256SUMS`。下载 `release-packages` 后可用 `sha256sum -c SHA256SUMS` 校验。便携 ZIP 解压后运行 `laPower.exe`，使用标准用户数据目录。首次验收覆盖 Windows、两种 Mac 架构和配置 udev 的 Linux 真机。

### 推送版本 Tag 自动发布

仅在明确发布时推送与清单一致的 `vX.Y.Z` Tag。CI 串行处理同一 ref，检查通过后用 `GITHUB_TOKEN` 创建草稿并上传八个包和校验文件，核对远端状态、大小与 SHA-256 后公开。失败时保留草稿，重试仅处理同标签、附件都在预期清单内的草稿。Windows 包未签名，macOS 使用临时签名，Linux 设备权限由用户配置。

## 质量检查

```bash
cargo test --locked -p lapower-core
cargo test --locked -p lapower --lib
cargo test --locked -p xtask
cargo xtask check
```

`cargo xtask check` 依次执行格式检查、全工作区 Clippy（`--all-targets --all-features -- -D warnings`）、默认特性工作区测试、版本检查、离线许可校验和基准正确性检查。错误会中断后续步骤。

修改 `usbpd-parser` 或 `witrn-hid` 的 feature 门时，须补跑 CI 的非默认 feature 组合检查：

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

## 测试与回归边界

- 普通功能增删改、UI 布局、样式、文案和选项变化默认不新增回归测试。
- 仅在涉及数据丢失/损坏、协议兼容、崩溃/死锁、安全边界、发布构建不变量或已确认的高影响历史缺陷时补充测试。
- 优先扩展现有核心测试，不为每个小功能新建测试文件、设计方案或 CI job。
- 按需手动运行性能基准、原生界面检查与真机长跑。

## 语言选择

在「设置 → 外观与语言 → 语言」可选择跟随系统、简体中文、繁體中文、English、日本語；切换立即生效并保存偏好，保留连接、记录、数据、图表范围、筛选与选中报文（重置设置回到自动模式）。

Linux 按第一项非空的 `LC_ALL → LC_MESSAGES → LANG` 检测；Windows / macOS 使用原生系统 locale，GPUI 在检测失败时回退英文。脚本标签 `Hans` / `Hant` 优先于区域判定；否则 `CN`/`SG` 与无区域 `zh` 对应简中，`TW`/`HK`/`MO` 对应繁中，`ja` 对应日文，其余含 `C`/`POSIX` 对应英文（统一规范化大小写、下划线与编码后缀；手动选择覆盖自动检测）。

```bash
LANG=en_US.UTF-8 ./laPower.AppImage
LC_ALL=ja_JP.UTF-8 ./laPower.AppImage
env -u LC_ALL LC_MESSAGES=zh_TW.UTF-8 LANG=en_US.UTF-8 ./laPower.AppImage
```

## 词典维护与翻译检查

`assets/locales/` 内的 `en.json`、`zh-CN.json`、`zh-TW.json` 和 `ja.json` 共用语义键及插值参数。`Preferences::t` 和 `Desktop::t` 以英文回退。`AppError` 保存 `code`、`params` 和可选的 `detail`，翻译错误时保留诊断。保持 PD 标准名、原始回复、单位与文件字段兼容。

## 开发展示工具

`tools/showcase/` 使用隔离的临时配置、120 秒模拟测量、原始 PD 帧和协议检测夹具。`cargo xtask showcase` 仅在示例程序启用 `showcase` 特性，默认生成 `zh-CN` 与 `en` 截图并输出到 `output/showcase/<language>/`（`--language` 仍可按需指定全部四语界面）。Windows 从隐藏窗口读回 D3D11 图像，其他平台用 GPUI 离屏渲染。逻辑视口为 1280 × 800，PNG 物理尺寸取决于缩放。报告复用应用绘制器。

```bash
cargo xtask showcase
cargo xtask showcase --language zh-CN,en --theme light,dark --page record,pd,trigger,detection,settings
cargo xtask showcase --language zh-TW,ja --theme light,dark --page record,pd,trigger,detection,settings
cargo xtask showcase --page report-image,report-long,report-video,protocol-report --output output/reports
```

逗号分隔的筛选条件可以组合。默认生成中英双语文档截图，按需通过 `--language zh-TW,ja` 核对全部四语界面；检查浅深主题、900 × 600 紧凑布局、缩放、PD 选中报文与协议状态。原生对话框、输入法、系统语言检测和设备连接另在目标平台验证。

## 性能测量

CPU、原生窗口和启动报告默认保存在 `bench/results/`。先保留同机参考报告，再复测改动。`--append` 同时回放模拟采集并校验消费回执。方法与历史数据见[性能基准与边界](PERFORMANCE.md)。

```bash
cargo xtask bench --verify-baseline
cargo xtask bench --output bench/results/reference.json
cargo xtask bench --compare bench/results/reference.json
cargo xtask window --rapid
cargo xtask window --rapid --append
cargo xtask startup --runs 10
cargo bench --locked -p lapower --bench stream
```

## CI 门禁

[CI 工作流](../.github/workflows/ci.yml) 的 `validate` 在 Linux 运行核心检查，`desktop` 测试 Windows 和 macOS，`crate-features` 检查协议库特性组合。手动运行和推送版本 Tag 才触发 `package` 与 `package-summary`。仅版本 Tag 推送触发 `release`。

## Linux 自行编译

Debian / Ubuntu 可使用以下构建依赖。原生文件选择器使用桌面的 XDG Portal。

```bash
sudo apt-get update
sudo apt-get install -y build-essential cmake pkg-config libudev-dev libfontconfig1-dev \
  libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libvulkan1
cargo run --locked
```

打包另装 `desktop-file-utils`、`dpkg-dev`、`rpm` 与 `appimagetool`。CI 固定 appimagetool 1.9.1 和 type2-runtime 20251108，使用 `APPIMAGETOOL_RUNTIME_FILE` 指定已校验的运行时。

### udev 规则（必需）

Debian / Ubuntu 可创建 `/etc/udev/rules.d/99-lapower.rules`，向活动本地桌面会话授予 WITRN HID 与 POWER-Z Bulk / CDC 串口权限：

```udev
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0716", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0063", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0061", TAG+="uaccess"
SUBSYSTEM=="tty", ATTRS{idVendor}=="5fc9", TAG+="uaccess"
```

执行 `sudo udevadm control --reload-rules` 后重新插拔仪表再启动应用。无 systemd-logind 桌面会话的环境请改用发行版设备组权限规则。

## macOS 自行编译

安装 Xcode 和 Command Line Tools 后运行 `cargo run --locked`。`cargo xtask dist` 以 macOS 12.0 为部署目标，校验 Mach-O 架构、最低版本、应用元数据、ad-hoc 签名与 DMG。Intel、Apple Silicon 和 macOS 12 的实际兼容性须在对应机器上验收。

## 外部温度服务

laPower 支持**仪表自带温度**与**外部 TCP 温度服务**两种来源（WITRN 取自 HID 报告，POWER-Z 取自 ADC 快照）。

### 选择温度来源

在「监控」命令栏展开 `温度服务` 右侧箭头配置：

| 字段 | 说明 | 默认 |
| --- | --- | --- |
| `来源` | `仪表` = 仪表温度；`外部` = TCP 温度服务 | `外部` |
| `IP` | 服务器地址（仅 `外部` 可用） | `127.0.0.1` |
| `端口` | 服务器端口（仅 `外部` 可用） | `1573` |

连接/断开通过主按钮操作，**连接期间不可切换来源**。`仪表` 源随仪表断开自动复位（前端在连接状态变化时清除实时读数并解锁来源选择）；`外部` TCP 会话独立于仪表连接。接入后可在读数卡、`显示` 第四个 Y 轴及 CSV `Temp(°C)` 列中使用。

### 协议与示例

极简明文 TCP 协议（laPower 作为客户端连入，无握手或心跳，每行一个摄氏度十进制数并以 `\n` 结尾，如 `25.125\n`）：

- **连接超时 5 秒**（IPv4 优先于 IPv6）。
- **发送间隔不限**：250 ms 读超时循环仅继续等待而不主动断线；支持 TCP 分片半行续接，单行超过 256 字节按坏行丢弃至下一换行；服务端 EOF 触发前端断开状态。

仓库内置无第三方依赖的 Python 示例（[`temperature-example/network_server.py`](../temperature-example/network_server.py) 与 [`temperature-example/network_client.py`](../temperature-example/network_client.py)）：

```bash
python temperature-example/network_server.py
```

自建服务端示例核心（跨机访问请绑定 `0.0.0.0`）：

```python
import socket

server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("0.0.0.0", 1573))
server.listen(1)

conn, addr = server.accept()
while True:
    temperature = read_your_sensor()      # 返回 float
    conn.sendall(f"{temperature}\n".encode())
```

### 故障排查

- **连接超时**：检查 IP、端口、跨机服务端是否绑定 `0.0.0.0` 及防火墙放行情况。
- **已连接但显示 `—`**：确保仅发送纯数字加换行（LF/CRLF 均可），勿附带单位或 JSON 包装。
- **数值异常跳变**：检查是否缺失换行符导致多条数据拼接并超过 256 字节被丢弃。
- **无法切换 `来源`**：先点击 `温度服务` 主按钮断开连接。

## 参与贡献

1. Fork 仓库并创建分支。
2. 完成改动后运行对应范围的核心质量检查（`cargo xtask check`）。
3. 遵循 rustfmt，保持数据处理与协议库独立于 GPUI。
4. 新增设备型号或固件前，须以实机样本确认字节布局与量程，并遵守[测试与回归边界](#测试与回归边界)。
