# Unreleased

## 桌面界面

- 监控、PD 分析、协议控制和设置改用 GPUI 原生窗口。保留原有导航、读数面板、图表、时间线和分栏布局，重新设计浅深主题、数字读数、通道配色和操作控件。
- 采集数据在 Rust 端按序写入分块列存储后确认消费。图表按时间和像素列保留极值与缺测断点，光标与选区统计读取原始样本。导出和恢复写入使用固定快照。
- 保留四种界面语言、已有设置和 CSV、PD 捕获文件的兼容读取。开发时可用 `npm run dev:webview` 启动旧版对照。

## 构建与基准

- Windows x64 使用 Rust GNU 与 Zig CC 编译和链接，使用 Zig RC 编译资源。原生窗口使用 Direct3D 11。
- 新增 `npm run bench:gpui` 和 `npm run bench:gpui:window`，用于同机核对原有基准夹具、数值结果与图表交互时间。测量方法见[性能基准](../../docs/PERFORMANCE.md)。
