[English](en/ARCHITECTURE.md) | **简体中文**

← 返回 [README](../README.zh-CN.md)

# 技术架构

本文描述 laPower 的内部架构。操作说明见 [使用指南](USAGE.md)，构建与开发流程见 [开发与构建](DEVELOPMENT.md)。

- [仓库布局](#仓库布局)
- [GPUI 原生窗口](#gpui-原生窗口)
- [采集与消费](#采集与消费)
- [记录与图表](#记录与图表)
- [PD 分析与协议控制](#pd-分析与协议控制)
- [文件与退出](#文件与退出)
- [协议库](#协议库)
- [HID 报文布局](#hid-报文布局)
- [安全边界](#安全边界)
- [测试](#测试)

## 仓库布局

工作区的六个包共享 `Cargo.lock` 和版本。`app/src/main.rs` 启动桌面应用，`core/` 只处理数据和图表。三个仪表与协议库可以独立构建。`xtask/` 提供开发、验证和打包命令。

| 路径 | 职责 |
| --- | --- |
| `app/src/desktop/` | 窗口、主题与交互，监控、PD、协议控制、设置和文件任务 |
| `app/src/lib.rs`、`stream_commands.rs` | 会话状态、设备连接、录制段、采样率和异步关闭 |
| `app/src/hid_source.rs`、`km003c_session/` | WITRN HID 与 POWER-Z Bulk 数据源、设备时钟、CDC 控制 |
| `app/src/acquire.rs`、`stream.rs`、`events.rs` | 采样分窗、背压、合批消费、回执和界面通知 |
| `app/src/pd_capture.rs` | 报文日志、上下文解码、分代分页与流式导入 |
| `core/src/recording.rs`、`recording/` | 分块列、积分、统计、显示投影、光栅化和 CSV |
| `app/src/video_export.rs`、`video_export/` | 监控图片、协议检测图片和视频报告 |
| `assets/`、`app/icons/` | 四语词典、默认偏好、许可清单、界面图标与应用图标原稿和平台格式 |
| `bench/`、`tools/showcase/` | CPU 与窗口基准、历史参照和开发截图场景 |

## GPUI 原生窗口

`desktop/mod.rs` 创建 1280 × 800 的主窗口，最小尺寸为 900 × 600。`shell.rs` 和 `theme.rs` 负责标题栏、命令栏、工作区入口、底栏与主题，`menu.rs` 与 `dialog.rs` 分别承载锚定下拉浮层（`popover_frame`）和居中模态框，`scroll.rs` 提供纵向、可变行高列表与横向覆盖滚动条（`scrollbar` / `list_scrollbar` / `h_scrollbar`）。监控保留左侧读数、右侧主图和底部时间线，PD 支持上下或左右分栏，协议控制保留右侧命令历史，设置使用分区目录。`input.rs` 在 UTF-8 字符边界与平台 UTF-16 选区之间转换，处理输入法和剪贴板。

`Desktop` 管理界面状态，用 `Arc<AppState>` 访问设备与任务。设备操作、文件处理和耗时计算交给后台，完成后通过 GPUI 上下文更新实体。`SkinKey` 缓存主题与缩放计算结果，监控侧栏拆分为 `monitor::SidebarView` 并在读数与布局未变化时通过 `AnyView::cached` 复用 prepaint/paint，避免图表拖动、缩放或悬停时重建读数卡与微波形。`Preferences` 从 `settings.json` 的 `appSettings` 合并默认值，保留未知字段，兼容旧曲线偏移、背景透明度和临时恢复开关。语言变化只更新词典、菜单与显示。设置按修订号写入，经 `BufWriter` 缓冲写入同目录临时文件，刷新并同步后替换目标。

## 采集与消费

```mermaid
flowchart TB
  READER["读线程 · HID / Bulk"] -->|"分窗样本、PD 事件、末包"| QUEUE["有界通道 · 4096"]
  READER --> LOG["PD 日志与解码树"]
  QUEUE --> EMIT["合批消费线程"]
  EMIT --> FEED["Feed · Capture 与 Recording"]
  FEED -->|"consumed"| READER
  FEED -->|"Notice 与固定快照"| UI["GPUI 主线程"]
  LOG -->|"分代分页"| UI
  UI -->|"录制段与采样率屏障"| READER
  READER -.->|"电压与 PDO 缓存"| CDC["POWER-Z CDC 控制线程"]
  CDC <-->|"命令、进度与结果"| UI
  TEMP["TCP 温度线程"] --> FEED
  UI -->|"固定快照"| JOBS["统计、文件与报告任务"]
```

1. 每次连接分配新的 `generation`、停止标志、单调时钟起点、墙钟锚点和从 1 开始的样本序号。`HidSource` 阻塞读一份报告，再排空主机队列。`stamp_drained` 以设备节拍回推积压样本的接收时间，遵守上次样本和最近屏障的下界。POWER-Z 使用瞬时 ADC 或 AdcQueue，队列模式失败时通知窗口回退。macOS 在采集期间持有 `NSProcessInfo` activity，录制时同时抑制空闲睡眠。
2. 读线程按采样间隔封口。电压、电流、功率、有效 D+/D− 取窗口均值，CC、温度和时间戳取末帧。双向电流抵消时另存电流与功率的幅值均值。已选样本队列和交付通道各容纳 4096 项。积压达到 8192 个未确认样本或已选队列溢出时停止并报告错误。
3. `emit_loop` 空闲时阻塞等待，首项开始计时。测量或 PD 任一达到 64 项、等待达到 `clamp(4 × 采样间隔, 8 ms, 50 ms)` 或收到末包即交付。`Feed::consume` 在同一把锁内按代次和连续 `seq` 写入。重复序号跳过，空洞或错误的段号会令会话失败。只有写入及实时值更新完成后才能发布 `consumed` 并唤醒等待者。
4. 切换录制段或采样率时，读线程排空旧窗口，返回 `Boundary`。段切换在后台等待 `after_seq` 消费完毕。手动暂停保留屏障前的尾点。自动暂停按单调接收时间计算，电流及功率用幅值，容量达到 90% 提醒。自动暂停或达到上限时保留触发点，屏障确认前的同段余样只更新实时值并继续按序确认。段号为零时也只更新预览。
5. 温度可选仪表或独立的 TCP 会话。外部读线程按换行解析摄氏值，丢弃超过 256 字节的行并等待下一行。断线清除相应读数。无效或缺测信号以 `NaN` 进入记录。

## 记录与图表

`Recording` 将已满数据组织为每页 2048 点的不可变 `Block`，未满尾段先按 32 点 `TailChunk` 增量追加，凑满一页再封页，保存相对时间、墙钟、八路信号、采样间隔、段号和可选电流幅值。常量列以 `f64` 位模式比较，首次变化才分配稠密数组。快照共享 `Arc<Vec<Arc<Block>>>`、`Arc<Vec<Peaks>>`、`Arc<Vec<Arc<TailChunk>>>` 与打点映射，实现 `O(1)` 克隆，后续写入按需复制。限额按 112 字节/点折算。积分取区间右端样本的幅值，跳过录制段切换、缺测和超过 `max(2 秒, 8 × 该点采样间隔)` 的间隔。选区从自身首点起算。

`recording.rs` 与 `projection.rs` 维护四级 `Peaks` 极值金字塔（`16384 → 2048 → 256 → 32` 点，并在 32 点块保存有效性位图）。密集视窗按时间和像素列跳过整块或整组，保留首尾与最早的最小、最大值，按源下标排序、去重，跨缺测点断线。光标、统计及 CSV 使用原始样本。

`chart/paint.rs` 让主图与总览共享快照，各自复用纹理。主图先按上一帧边界通过 `prepare` 启动后台光栅化，与 GPUI 排版并行；总览条通过 `prepare_background` 在后台线程池光栅化并在活跃手势（`gesture_domain.is_some()`）期间冻结纹理缓存，避免 40 万–360 万点实时录制阻塞主线程或与主图争抢线程。绘制前核对实际尺寸、范围和曲线参数，按需重画；未缩放的实时录制态在右缘位移低于亚像素阈值时复用缓存纹理（主图 `< 0.25 px` 且 `< 100 ms`，总览 `< 1.0 px` 且 `< 500 ms`），手势、缩放、平移、暂停、尺寸或曲线参数变化则立即重绘。`recording/plot.rs` 最多使用六个线程（`MAX_STRIPS = 6`）分列绘制，并在填充阶段按实际活跃通道掩码（`touched_mask`）裁剪调色板混色。GPUI 负责刻度、通道彩色轴线与内向短刻度、打点、手柄与十字光标：Y 轴按图高自适应 3–7 档、采用 `NICE_STEPS` 与 `quantize_range` 量化、温度轴对称留白、电压组仅聚合可见通道、并以 `IDLE_AXIS_CEILING`（`[0.05 V, 0.01 A, 0.005 W, 0 °C]`）防止空载微弱噪声塌缩为溢出的科学计数刻度，左右留白随可见轴数动态伸缩。光标悬停绑定屏幕 `pointer` 位置，结合 `CrosshairCache` 缓存排版行，避免实时流漂移和悬停卡顿；监控左侧读数卡的 48 列微波形采用纯像素对齐 `paint_quad` 绘制并按 `≥ 100 ms` 节流。

连续鼠标拖动（平移、总览手柄与侧栏分隔条）采用纯 VSync 驱动的 `cx.notify()`（不在 `WM_MOUSEMOVE` 内执行未呈递的同步 `window.draw`，杜绝高回报率鼠标下 Win32 `WM_PAINT` 饥饿），离散滚轮输入在同一次派发中合并，交互结束后立即补齐脏快照并更新选区统计与跟随状态。`Feed::dirty` 合并普通界面刷新，监控、拖动中或其他页面、隐藏窗口的最小间隔分别为 16、80、250 ms（后台消费与回执不受界面节流影响）。暂停、末包和消费回执独立于刷新定时器。

## PD 分析与协议控制

`PdLog` 捕获时按对话上下文解码。报文的 `seq` 等于解码日志下标，从 0 开始。分隔行、只有摘要或旧 `meta` 的记录只占时间线行。日志、合批队列和列表共享 `Arc<PdEvent>`，原始帧随事件保存。通道拥塞时暂存最多 256 个通知，`Notice::Pd` 提供代次和已捕获末序号。列表和导出从各自游标补齐到固定终点，每页最多 512 条。50 万条提示，100 万条原始帧停止接收。

清空与导入均切换代次。导入在私有日志中流式解析 v1/v2，重放原始帧重建上下文，保留旧解码树。全部成功后一起替换日志和时间线，丢弃过期查询。列表暂停、筛选和分栏独立于捕获开关。报文表通过 `gpui::list(ListState)` 可变行高 SumTree 虚拟化渲染多行折行摘要，并与表头共享水平滚动状态（`h_scroll`）；报文表与三层横向解码详情面板均支持独立水平滚动条（`h_scrollbar`）与 `Shift + 滚轮` 横向滚动。

`km003c_session/trigger_worker.rs` 在 CDC 线程处理协议请求，`desktop/protocol/` 按设备代次和请求 ID 接收进度与终态。命令历史按 64,000 字节预算截断并淘汰旧条目。使用历史、检测结果或 PDO 填充表单后，用户点击触发才发送请求。

## 文件与退出

- `desktop/files.rs` 在用户选定目标后冻结 CSV 数据及 PD 末序号。后台使用缓冲读写，完成同步后提交同目录临时文件。联合导出先准备两份文件，第二份提交失败时提示已经保存的文件名。CSV 支持历史时间列、设备信息、打点、采样间隔、录制段和幅值字段，单行最多 1 MiB。文件格式见[使用指南](USAGE.md#文件格式)。
- `desktop/reports/` 打开面板时冻结记录或检测结果。监控报告使用 256 桶投影，生成图片或逐帧视频。Windows 用 Direct2D 和 Media Foundation，其他平台用 tiny-skia 与 OpenH264，macOS 还支持 VideoToolbox。目标凭据单次使用，编码任务独占，取消或失败时释放临时文件。
- `desktop/files/recovery.rs` 排他锁定 `recording-recovery/` 下的临时 CSV，通过 `work_quiet` 在后台静默追加新行并回写固定宽度表头（不触发多余 UI 重绘）：常规采样约每秒落盘一次，高采样率（`≥ 200 Hz`）放宽至每 3 秒一次，暂停、断开与关闭时立即 `force` 落盘。历史打点或来源改变时先写完整新快照再移除旧文件。扫描兼容 `*.partial.csv` 和 `*.partial-2.csv` 等编号文件。
- 关闭窗口时异步停止生产者，再等待消费者和其余工作线程。核对 `End` 与实际消费游标后完成末次落盘。`finish_shutdown` 要求线程已退出、代次相符且 `produced == consumed == last_seq`。通过后清理正常收尾的临时文件。失败时保留恢复数据。显式退休只适用于已停止、已回收线程且有末包的会话，保留实际消费计数。

## 协议库

工作区内置三个独立协议 crate（`publish = false`，独立于桌面界面），`usbpd-parser` 与 `witrn-hid` 源于退役的 `WITRN-API-RS`（最后导入 `30c4bdb`），随应用共享 `workspace.package.version` 并采用 LGPL-3.0-or-later（来源与范围见 [`COPYRIGHT`](../COPYRIGHT)）。

### `crates/usbpd-parser`

拆分为 `header`、`data_msg`、`ext_msg`、`pdo`、`rdo`、`vdo`、`crc`、`context`、`render`，覆盖控制/数据/扩展报文、Hard/Cable Reset 与 Structured VDM 2.1，输出带位范围和渲染文本的字段树；默认开启 `vendor-ids`（内嵌 13,542 条 USB-IF 厂商表）与 `serde`。

### `crates/witrn-hid`

`device.rs` 封装设备打开与读取，`general.rs` 解码测量帧为 `GeneralSample`（`voltage`、`current`、`power = voltage × current`、`dp`/`dn`、`cc1`/`cc2`、`temperature: Option<f32>`、`ah`/`wh` 仪表累加器）。

### `crates/km003c`

Interface 0 Vendor Bulk 与 CDC 串口控制：`protocol::auth`（AES-128-ECB）、`protocol::queue`（20 字节 AdcQueue）、`transport::bulk`（连接、认证、StartGraph/StopGraph）、`trigger`（CDC 命令）及 `detection`（有时限可取消的扫描/回退/补探状态机，普通/完整预算 240/420 秒，正常结束或取消后 15 秒内复位并验证 5 V）。

- `TriggerSession::run_with_detection` 通过 `Notice::TriggerProgress` 传递绑定设备代次和请求 ID 的快照；协议能力项区分 PD 与 UFCS（保留 `NUM` 编号），`VoltageCache` 仅由唯一 Bulk 采集线程写入并用 5 个新鲜样本中位数校验（5 V `vSafe5V` 容差 ±500 mV，其余目标按 `max(200 mV, 3%)`，500 ms 稳定期、最长 12 秒）。
- 列表扫描的空闲超时为 `entry list` 45 秒（`IDLE_LIST`）、`entry list+` 90 秒（`IDLE_LIST_PLUS`），未返回 `done` 时按 `entry list+ → entry list → 剩余协议逐项补探` 优雅回退；检测忽略列表扫描中的 PD 状态，独立执行 `reset → entry pd → pd pdo`；PD 版本优先采用完整非扩展 `Get_Revision` 帧，其次为扫描明确声明的 PD 3.0/3.1/3.2，最后为结构化 PDO 下限（PPS ≥ 3.0、EPR ≥ 3.1、SPR AVS ≥ 3.2）。

## HID 报文布局

WITRN 报告固定 **64 字节**（小端编码），第 0 字节为报告类型（`0xFF` 为测量帧）：

| 偏移 | 类型 | 字段 | 校验 |
| --- | --- | --- | --- |
| 0 | `u8` | 报告类型，必须为 `0xFF` | 不符则拒帧 |
| 14–17 | `f32` | 累计容量 Ah（仪表累加器） | 非有限值拒帧 |
| 18–21 | `f32` | 累计能量 Wh（仪表累加器） | 非有限值拒帧 |
| 26–29 | `u32` | 运行时长（秒） | — |
| 30–33 | `f32` | D+ 电压 | — |
| 34–37 | `f32` | D− 电压 | — |
| 42–45 | `f32` | 温度 (°C) | 超出 −40 – 150 视为无温度 |
| 46–49 | `f32` | 总线电压 (V) | 超出 0 – 60 拒帧 |
| 50–53 | `f32` | 总线电流 (A) | 超出 −20 – 20 拒帧 |
| 55 | `u8` | CC1 电压（值 ÷ 10） | — |
| 56 | `u8` | CC2 电压（值 ÷ 10） | — |

功率由 `voltage × current` 计算；电流范围放宽至 ±20 A 以容纳过冲，温度越界仅置空而不丢帧；协议暂未启用校验和验证，新增型号/固件须以实机样本确认布局。

## 安全边界

文件入口为原生选择器、启动时的首个 CSV/JSON 文档参数和应用目录。背景图限本地 PNG、JPEG、WebP，最多 25 MiB，解码时限制尺寸和内存。`LAPOWER_PROFILE_DIR` 可为测试隔离设置、背景及恢复目录。词典、图标和许可文本随程序内置。更新检查由用户手动触发，`updates.rs` 限定仓库、版本标签和响应大小。外部温度服务由用户主动连接。

## 测试

`cargo xtask check` 覆盖工作区静态检查、单元与集成测试、版本、离线许可和基准正确性。测试使用真实的采样与合批实现、模拟设备输入、兼容文件和 `test/fixtures/pd-summary-golden.json`。`cargo xtask showcase` 通过示例特性启用开发场景。原生交互、同机测量和真机长跑的边界见[性能基准与边界](PERFORMANCE.md)。
