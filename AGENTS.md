# AGENTS.md

本文件为在 laPower 仓库工作的编码助手提供项目约定，适用于整个仓库；子目录中的 `AGENTS.md` 可在其作用范围内补充或覆盖这些约定。用户的明确指令优先。

## 项目与入口

laPower 是用 Rust 和 GPUI 实现的 USB 电力监测与 USB-PD 协议分析桌面应用，支持 WITRN 与 POWER-Z 仪表。

开始修改前，先查看相关模块与现有实现，并按任务阅读：

- `docs/DEVELOPMENT.md`：环境、构建、测试边界、国际化、发布与截图流程。
- `docs/ARCHITECTURE.md`：线程、消费回执、数据流、协议、存储与安全边界。
- `docs/PERFORMANCE.md`：性能测量、数据完整性与基准限制。
- `docs/USAGE.md`：当前用户工作流、设置和文件格式。

命令和配置以工作区各 `Cargo.toml`、`.cargo/config.toml`、`xtask/src/main.rs`、`scripts/windows.ps1` 和 `.github/workflows/ci.yml` 为准。

| 路径 | 职责 |
| --- | --- |
| `app/src/desktop/` | GPUI 窗口、监控、PD、协议控制、设置、文件与报告界面 |
| `app/src/` | 设备采集、流控制、原生消费、平台集成与报告导出 |
| `core/src/` | 分块列存储、积分与统计、图表投影和光栅化、CSV |
| `assets/` | 四语词典、默认设置、Fluent 图标和离线许可清单 |
| `xtask/` | 校验、组件审计、基准、截图、版本与发布工具 |
| `crates/usbpd-parser/` | 独立 USB-PD 解析库 |
| `crates/witrn-hid/` | 独立 WITRN HID 协议库 |
| `crates/km003c/` | 独立 POWER-Z Bulk、AdcQueue 与 CDC 控制库 |
| `test/fixtures/` | 由 Rust 测试读取的 PD 摘要参考数据 |
| `bench/` | 性能工具与受版本控制的基准 |
| `tools/showcase/` | 虚拟设备和原生窗口、报告截图工具 |
| `scripts/`、`changelog/`、`docs/` | 构建与发布脚本、更新日志和多语言文档 |
| `temperature-example/` | 外部 TCP 温度服务示例 |

## 环境与常用命令

在仓库根目录执行命令。使用 Rust stable、rustfmt 和 Clippy，维护 `Cargo.lock`。Windows x64 需要 PowerShell 7、Rust GNU 主机工具链、Zig 0.17.1 和 cargo-zigbuild 0.25.1。每个 PowerShell 会话先运行 `. ./scripts/windows.ps1`，或将 Cargo 参数直接传给脚本，例如 `./scripts/windows.ps1 run --locked`。macOS 需要 Xcode 与 Command Line Tools，Linux 的系统依赖与 udev 配置见开发文档。

```sh
cargo fetch --locked
cargo run --locked
```

- `cargo build --locked --release -p lapower` 构建原生程序。`app/build.rs` 生成图标表并在 Windows 上用 Zig RC 编译程序资源。修改词典、图标或默认值后重新编译。
- `cargo xtask dist` 构建本机安装包，写入 `dist/packages/`。各平台的额外打包工具见开发文档。
- `cargo xtask showcase` 用模拟数据绘制原生窗口与报告，默认写入 `output/showcase/`。用 `--language zh-CN --theme light --page record` 选择场景。

使用 PowerShell 7 运行 `./scripts/clean.ps1`，默认清理 `output/` 和 `bench/results/`。`-Level incremental` 再清理仓库内 `target/` 下 debug/release 的增量缓存（含交叉编译目标），`-Level build` 再清理完整 `target/` 与 `dist/`。所有档位支持 `-DryRun`。清理前关闭相关进程，先检查全部路径与 Git 跟踪状态，拒绝目标或祖先链接，等待删除结束并报告失败。保留源码、已跟踪文件、基准基线、用户测量文件、应用恢复数据和仓库外缓存，禁止用 `git clean -xfd` 或全仓通配删除扩大范围。

## 实现与风格

- 保持改动聚焦于任务，沿用现有模块、命名与错误处理；保留用户已有修改，避免无关重构和全仓格式化。
- 数据处理保持独立于 GPUI，界面逻辑放入现有视图、界面原语或装配模块。设备、文件与耗时计算交给后台任务。
- Rust 使用四空格缩进和 rustfmt。文件使用 UTF-8、LF 和末尾换行。
- 界面复用 `app/src/desktop/theme.rs` 的主题和控件。新增或修改界面时检查浅深主题、窄窗口、缩放和四种语言。
- 三个协议 crate 保持独立于桌面界面，版本通过工作区继承。应用代码采用 GPL-3.0-only，协议库采用 LGPL-3.0-or-later，保留第三方资源的许可证与来源声明。

## 数据、协议与运行边界

- 测量流的 `generation`、连续 `seq`、录制段边界、消费 ACK、背压和末包回执共同保证数据完整性。修改采集、暂停、断开或退出路径时，不把已发送视为已消费，不通过伪造 ACK、静默丢点或放宽退出校验掩盖错误。
- 停止后台任务时保持先生产者、后消费者的顺序；主线程不能同步等待后台线程退出。保留异步关闭与显式终态会话处理。
- PD 日志的 `seq` 对应报文下标，分隔行不占序号；清空或导入替换必须切换 `generation`，避免历史文件与实时流混合。
- 原始测量数据使用分块列存储。图表降采样只改变显示投影，光标和统计仍使用原始样本；保护固定快照、缺测区间、录制段和能量积分语义。
- 修改 CSV、PD 捕获或恢复文件时维护历史格式兼容、元数据和分块读写约束。失败时保留可恢复数据，不能为了通过测试删除恢复路径。
- 新设备或固件的字节布局、量程与时序必须由实机样本确认；模拟结果不能证明硬件协议正确。
- 文件访问以用户选择、显式启动参数和受控应用目录为边界。导出先写同目录临时文件。图标、词典与许可文本离线内置，不引入远程资源。
- 更新检查保持用户手动触发，项目链接由后端校验；不要在启动或进入设置时新增自动网络请求。

## 验证与测试边界

按改动范围运行相关现有检查；纯文档修改检查内容、路径、链接和差异即可。代码修改先运行对应领域测试；交付前覆盖受影响的核心检查，不能把未运行的检查记为通过。

```sh
cargo xtask check
```

依次运行工作区格式检查、Clippy（所有目标和特性，警告按错误处理）、工作区测试、版本校验、离线组件校验和基准正确性校验，遇错即停。

- 用 `cargo test --locked -p lapower-core`、`cargo test --locked -p lapower --lib` 或 `cargo test --locked -p usbpd-parser` 等命令定向检查。
- 普通功能增删改、UI 布局、样式、文案和选项变化默认不新增回归测试。仅在数据丢失或损坏、协议兼容、崩溃或死锁、安全边界、发布构建不变量或已确认的高影响历史缺陷涉及的场景补充测试。
- 优先扩展现有核心测试，不为每个小功能新增测试文件、设计文档或 CI job；不要使用仅复述实现的断言。
- 修改 `usbpd-parser` 或 `witrn-hid` 的 feature 门时，按 CI 的 `crate-features` 任务补跑非默认组合的测试与 Clippy。
- 修改构建、资产或性能基准时，按需执行 `cargo xtask components --check`、`cargo xtask showcase` 与 `cargo xtask bench --verify-baseline`。性能优化使用同机前后对照，不能手改基准或降低阈值来消除退化。
- `cargo xtask bench`、`cargo xtask window --rapid`（可加 `--append`）、`cargo xtask startup --runs 10` 和真机长跑按需运行。区分 CPU 测量、模拟输入、原生 GUI 与真实仪表的验证结果。

## 国际化与文档

- 用户可见文案使用 `Preferences::t` 或 `Desktop::t`。`assets/locales/` 下的 `en.json`、`zh-CN.json`、`zh-TW.json`、`ja.json` 分别维护英文、简中、繁中和日文，英文为缺词回退。使用语义键名并保持各语言插值参数一致。
- 语言切换不能重新连接设备、清空记录或重建会话数据。
- 后端错误沿用 `{code, params, detail?}`，由前端翻译并保留原始诊断。PD 标准名称、原始报文、单位和文件字段保持兼容。
- 用户文档以简中为内容基准。README、使用指南、开发指南、架构、性能、协议库 README 与更新日志均维护中英双语（0.2.2 及以前更新日志仅保留简中）。相关行为变动时同步对应内容，优先使用同语言链接。
- 不增加翻译哈希、逐条同步检查或文档专用 CI；翻译内容人工校对，不使用翻译 API 生成发布日志。

## 依赖、版本与发布

- 修改 Cargo 运行依赖、内置组件或许可输入后，运行 `cargo xtask components` 更新并提交 `assets/third-party-components.json` 与 `assets/legal-notices.json`，再运行 `cargo xtask components --check`。缺少依赖源码时先运行 `cargo fetch --locked`。不要手改生成清单。
- 版本统一使用 `cargo xtask version X.Y.Z`，不逐个手改清单或锁文件。发布准备使用 `cargo xtask release prepare X.Y.Z --date YYYY-MM-DD --dry-run` 预览，确认版本和日期后再执行去掉 `--dry-run` 的命令。
- 日常更新日志维护 `changelog/unreleased/zh-CN.md`；发布前整理中文并生成、校对英文。历史正文保存在 `changelog/<version>/`，根目录 `CHANGELOG.md` 只维护索引。
- 每次发布准备必须用 `cargo xtask showcase --output docs/screenshots` 重新生成全套文档截图（共 36 张，含协议检测与报告示例）并逐张检查中英双语 × 浅深主题 × 四页面的 16 张必检截图，同步中英双语 README 的截图说明。详细顺序见开发文档的发布流程。
- 正式发布的安装包统一由 GitHub Actions 构建、校验并上传。本地完成发布文案、截图和必要质量检查后推送版本 Tag，无需本地预构建安装包。
- 推送 `vX.Y.Z` Tag 会触发 CI 打包并自动公开 Release；只在用户明确要求发布时执行。编写文档或普通功能修改不自动升版、归档日志或发布。

## 生成文件与交付

- `target/`、`dist/`、`output/`、`bench/results/` 与本地工具缓存不提交。
- `assets/`、`licenses/`、`bench/baselines/`、`test/fixtures/` 和 `docs/screenshots/` 是有意跟踪的文件，按各自维护流程更新。
- 开发模拟和截图逻辑保持在 `tools/showcase/`，仅在 `showcase` 特性启用时编译，正式安装包使用默认特性。
- 提交前查看 `git diff` 和 `git status`，确认没有无关变更。提交标题沿用现有 `fix:`、`feat:`、`docs:` 等简洁前缀。
- 交付时说明实际改动、运行的验证、未验证的平台或硬件路径；遇到环境限制时记录具体原因。
