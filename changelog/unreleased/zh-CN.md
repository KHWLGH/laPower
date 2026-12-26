# Unreleased

## 桌面界面

- 监控、PD 分析、协议控制和设置改用 GPUI 原生窗口。保留原有导航、读数面板、图表、时间线和分栏布局，重新设计浅深主题、数字读数、通道配色和操作控件。
- 采集数据在 Rust 端按序写入分块列存储后确认消费。图表按时间和像素列保留极值与缺测断点，光标与选区统计读取原始样本。导出和恢复写入使用固定快照。
- 保留四种界面语言、已有设置和 CSV、PD 捕获文件的兼容读取。自动暂停和容量上限在触发样本处停止写入，同批剩余样本仍更新实时读数。

## 构建与基准

- Windows x64 使用 Rust GNU 与 Zig CC 编译和链接，使用 Zig RC 编译资源。原生窗口使用 Direct3D 11。
- 移除旧版 WebView、JavaScript 构建链和 npm 依赖。使用 `cargo run --locked` 启动，`cargo xtask check` 统一执行质量检查，`cargo xtask dist` 生成本机安装包。Windows 的环境初始化见[开发指南](../../docs/DEVELOPMENT.md)。
- `cargo xtask showcase` 直接生成四语浅深主题的原生界面和报告截图。离线组件与许可清单由 Rust 工具根据四个桌面目标的依赖生成。
- 优化八通道列写入，使用 `cargo xtask bench`、`cargo xtask window --rapid` 和 `cargo xtask startup` 核对计算、交互与启动表现。保留历史基准和旧版数值、投影参考，详见[性能基准](../../docs/PERFORMANCE.md)。
