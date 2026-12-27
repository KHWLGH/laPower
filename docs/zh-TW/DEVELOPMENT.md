[English](../en/DEVELOPMENT.md) | [简体中文](../DEVELOPMENT.md) | **繁體中文** | [日本語](../ja/DEVELOPMENT.md)

← 返回 [README](../../README.zh-TW.md)

# 開發與建置

- [環境要求](#環境要求)
- [建置與運行](#建置與運行)
- [發佈流程](#發佈流程)
- [質量檢查](#質量檢查)
- [測試與迴歸邊界](#測試與迴歸邊界)
- [語言選擇](#語言選擇)
- [詞典維護與翻譯檢查](#詞典維護與翻譯檢查)
- [開發展示工具](#開發展示工具)
- [效能測量](#效能測量)
- [CI 門禁](#ci-門禁)
- [Linux 自行編譯](#linux-自行編譯)
- [macOS 自行編譯](#macos-自行編譯)
- [外部溫度服務](#外部溫度服務)
- [參與貢獻](#參與貢獻)

## 環境要求

應用程式使用 Rust stable、GPUI 0.3.0 和 `Cargo.lock` 鎖定的相依套件。安裝 Git、rustup、rustfmt 及 Clippy。三個協定函式庫均從工作區根 `Cargo.toml` 繼承 `rust-version = "1.85"`。Windows 10/11 x64 使用 PowerShell 7、Rust GNU、Zig 和 Direct3D 11。Linux 需要 X11 或 Wayland 及顯示卡驅動程式，macOS 需要 Xcode 和 Command Line Tools。

## 建置與運行

以下命令在儲存庫根目錄執行。Linux 請先安裝下方的[系統相依套件](#linux-自行編譯)。

```bash
git clone https://github.com/KHWLGH/laPower.git
cd laPower
```

### Windows x64 的 Zig 建置

將 Zig 0.17.1 和 cargo-zigbuild 0.25.1 加入 PATH。首次安裝 Rust GNU 主機工具鏈，每個新的 PowerShell 工作階段再執行第二行。

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component clippy,rustfmt
. ./scripts/windows.ps1
```

`scripts/windows.ps1` 透過 `zig cc` 編譯本機工具轉接程式，由 Zig 負責 C/C++ 編譯和 Rust 連結，`zig rc` 負責 Windows 資源。GPUI 使用系統 D3DCompiler_47 編譯著色器。轉接程式和 Zig 快取預設存放在 `target/`。執行單一命令可用 `./scripts/windows.ps1 run --locked` 或 `./scripts/windows.ps1 xtask check`。

完成本機環境設定後，三個系統共用以下 Cargo 命令。

```bash
cargo fetch --locked
cargo run --locked
cargo build --locked --release -p lapower
cargo xtask --help
```

`app/src/desktop/mod.rs` 建立原生視窗，`app/build.rs` 產生圖示表。詞典、預設值、圖示和授權全文在編譯時嵌入。指定 `LAPOWER_PROFILE_DIR` 可將偏好與背景隔離至 `data/`，復原檔案置於 `cache/`。

`cargo xtask dist` 建置目前平台的發行程式與安裝包，輸出至 `dist/packages/`。Windows 打包還需要 PATH 中的 WiX 3.14（`candle.exe`、`light.exe`、WixUIExtension）和 NSIS 3（`makensis.exe`）。

### 分級清理

在 PowerShell 7 執行 `./scripts/clean.ps1`。預設層級 `temp` 清除 `output/` 與 `bench/results/`。`-Level incremental` 另清理 `target/` 內各平台 debug 和 release 的增量目錄。`-Level build` 清理預設範圍及完整 `target/`、`dist/`。先關閉相關程式，再預覽所選層級。

```powershell
./scripts/clean.ps1 -Level build -DryRun
./scripts/clean.ps1 -Level build
```

清理工具會檢查所有目標、路徑中的符號連結或接合點及 Git 索引，等待刪除完成並回報錯誤。儲存庫外的自訂 `CARGO_TARGET_DIR`、全域相依快取、應用程式復原資料與已追蹤檔案均在清理範圍之外。

### 執行元件清單

變更執行時相依套件、內建資源或授權材料後，重新產生並提交 `assets/third-party-components.json` 與 `assets/legal-notices.json`。「關於」頁面依需求讀取授權全文。

```bash
cargo xtask components
cargo xtask components --check
```

工具使用 `--locked --offline` 查詢四個目標的 Cargo metadata 和 normal 相依樹，排除工作區成員、開發與建置相依套件及程序巨集。全文來自專案授權、本機 Cargo 原始碼和固定版本的[補充材料](../../licenses/README.md)。從原始碼封存檔建置時先安裝工具鏈與系統相依套件，再用 `cargo fetch --locked` 取得各目標的相依原始碼。自有貢獻與上游材料的授權範圍見 [COPYRIGHT](../../COPYRIGHT)。

## 發佈流程

日常僅維護 `changelog/unreleased/zh-CN.md`。發佈前由開發助手整理合併重複項目、編寫面向使用者的簡體中文說明並產生校對 `en.md`（不要求逐句對應，不使用翻譯 API）。

```bash
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD --dry-run
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD
cargo xtask release notes
cargo xtask showcase --output docs/screenshots
```

將預留位置替換為版本和日期，先檢查預覽。`prepare` 要求雙語草稿都有內文且目標目錄尚未建立。正式執行時封存到 `changelog/<version>/`，更新工作區版本、鎖定檔及 `CHANGELOG.md`，產生 `dist/release-notes.md` 後重設草稿。`release notes` 可從封存檔重新產生發佈說明。

### 發佈前更新文件截圖

發佈前先封存並同步版本，再執行上方截圖命令。完整集合共 72 張，包含四語 × 淺深主題 × 監控、PD 分析、協定控制和設定的 32 張必檢截圖，另有 8 張協定檢測和 32 張報告範例。逐張檢查語言、主題、標題列、裁切、圖表和版本，同步四語 README，執行 `cargo xtask check` 後再提交發佈變更。

### 文件維護範圍

README、使用指南和本開發指南維護中（簡/繁）、英、日四語；技術架構、效能說明、協定庫 README 和更新記錄維護中英雙語（0.2.2 及以前僅保留簡中，不補英文佔位頁）。主要文件優先連結同語言版本，繁體頁面對次要文件優先連結簡中，日文頁面優先連結英文並註明語言。不新增翻譯雜湊或文件專用 CI。

### 更新記錄連結

版本正文存放於 `changelog/<version>/`，根目錄 `CHANGELOG.md` 僅作為版本索引並保留原錨點。正文內部相對連結以檔案所在目錄為基準（如 `../../docs/USAGE.md`），GitHub Release 渲染時自動固定到對應版本 Tag。

### 單獨設定版本

`cargo xtask version` 檢查並輸出目前版本。`cargo xtask version X.Y.Z` 同步根目錄 `Cargo.toml` 和 `Cargo.lock` 中所有本機套件的版本，成員使用 `version.workspace = true`。

### 手動建置與首次驗收

在 GitHub **Actions → CI → Run workflow** 選擇分支或 Tag 可手動觸發打包（不會建立或公開 Release）：

| 目標 | Runner | Rust target | 安裝包 |
| --- | --- | --- | --- |
| Windows x64 | `windows-2022` | `x86_64-pc-windows-gnu` | MSI、NSIS EXE（`_setup`）、便攜 ZIP |
| Linux x64 | `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | DEB、RPM、AppImage |
| macOS Intel | `macos-26-intel` | `x86_64-apple-darwin` | DMG |
| macOS Apple Silicon | `macos-26` | `aarch64-apple-darwin` | DMG |

四個目標完成後，`cargo xtask release verify` 要求八個非空安裝包的檔名與版本完全相符，並產生 `SHA256SUMS`。下載 `release-packages` 後可用 `sha256sum -c SHA256SUMS` 驗證。便攜 ZIP 解壓後執行 `laPower.exe`，使用標準使用者資料目錄。首次驗收涵蓋 Windows、兩種 Mac 架構及設定 udev 的 Linux 實機。

### 推送版本 Tag 自動發佈

僅在確定發佈時推送符合清單版本的 `vX.Y.Z` Tag。CI 依序處理同一 ref，檢查通過後用 `GITHUB_TOKEN` 建立草稿並上傳八個包與校驗檔，核對遠端狀態、大小和 SHA-256 後公開。失敗時保留草稿，重試僅處理相同標籤且附件皆在預期清單內的草稿。Windows 安裝包未簽章，macOS 使用臨時簽章，Linux 裝置權限由使用者設定。

## 質量檢查

```bash
cargo test --locked -p lapower-core
cargo test --locked -p lapower --lib
cargo test --locked -p xtask
cargo xtask check
```

`cargo xtask check` 依序執行格式檢查、全工作區 Clippy（`--all-targets --all-features -- -D warnings`）、預設特性工作區測試、版本檢查、離線授權驗證和基準正確性檢查。發生錯誤即停止。

修改 `usbpd-parser` 或 `witrn-hid` 的 feature 門時，須補跑 CI 的非預設 feature 組合檢查：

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

## 測試與迴歸邊界

- 普通功能增刪改、UI 佈局、樣式、文案和選項變化預設不新增迴歸測試。
- 僅在涉及資料丟失/損壞、協定相容、崩潰/死鎖、安全邊界、發佈建置不變量或已確認的高影響歷史缺陷時補充測試。
- 優先擴展現有核心測試，不為每個小功能新建測試檔案、設計方案或 CI job。
- 視需要手動執行效能基準、原生介面檢查與實機長時間測試。

## 語言選擇

在「設定 → 外觀與語言 → 語言」可選擇跟隨系統、简体中文、繁體中文、English、日本語；切換立即生效並儲存偏好，保留連線、記錄、資料、圖表範圍、篩選與選中報文（重設設定回到自動模式）。

Linux 按第一項非空的 `LC_ALL → LC_MESSAGES → LANG` 偵測；Windows / macOS 使用原生系統 locale，GPUI 在偵測失敗時回退英文。指令碼標籤 `Hans` / `Hant` 優先於區域判定；否則 `CN`/`SG` 與無區域 `zh` 對應簡中，`TW`/`HK`/`MO` 對應繁中，`ja` 對應日文，其餘含 `C`/`POSIX` 對應英文（統一規範化大小寫、底線與編碼後綴；手動選擇覆蓋自動偵測）。

```bash
LANG=en_US.UTF-8 ./laPower.AppImage
LC_ALL=ja_JP.UTF-8 ./laPower.AppImage
env -u LC_ALL LC_MESSAGES=zh_TW.UTF-8 LANG=en_US.UTF-8 ./laPower.AppImage
```

## 詞典維護與翻譯檢查

`assets/locales/` 內的 `en.json`、`zh-CN.json`、`zh-TW.json` 和 `ja.json` 共用語意鍵名及插值參數。`Preferences::t` 和 `Desktop::t` 以英文作為備援。`AppError` 保存 `code`、`params` 及選用的 `detail`，翻譯錯誤時保留診斷。維持 PD 標準名稱、原始回覆、單位和檔案欄位相容。

## 開發展示工具

`tools/showcase/` 使用隔離的臨時設定、120 秒模擬量測、原始 PD 訊框及協定檢測樣本。`cargo xtask showcase` 僅在範例程式啟用 `showcase` 特性，預設輸出至 `output/showcase/<language>/`。Windows 從隱藏視窗讀取 D3D11 影像，其他平台以 GPUI 離屏繪製。邏輯視窗為 1280 × 800，PNG 實際尺寸依縮放比例而定。報告沿用應用程式繪製器。

```bash
cargo xtask showcase
cargo xtask showcase --language zh-CN,zh-TW,en,ja --theme light,dark --page record,pd,trigger,detection,settings
cargo xtask showcase --page report-image,report-long,report-video,protocol-report --output output/reports
```

逗號分隔的篩選條件可以組合。檢查淺深主題、四語、900 × 600 緊湊版面、縮放、PD 所選報文和協定狀態。原生對話方塊、輸入法、系統語言偵測和裝置連線另在目標平台驗證。

## 效能測量

CPU、原生視窗和啟動報告預設儲存於 `bench/results/`。先保留同機參考報告，再重測變更。`--append` 同時重播模擬擷取並檢查消費回執。方法與歷史資料見[效能基準與邊界（簡體中文）](../PERFORMANCE.md)。

```bash
cargo xtask bench --verify-baseline
cargo xtask bench --output bench/results/reference.json
cargo xtask bench --compare bench/results/reference.json
cargo xtask window --rapid
cargo xtask window --rapid --append
cargo xtask startup --runs 10
cargo bench --locked -p lapower --bench stream
```

## CI 門禁

[CI 工作流程](../../.github/workflows/ci.yml) 的 `validate` 在 Linux 執行核心檢查，`desktop` 測試 Windows 與 macOS，`crate-features` 檢查協定函式庫的特性組合。手動執行與推送版本 Tag 才觸發 `package` 和 `package-summary`。僅版本 Tag 推送觸發 `release`。

## Linux 自行編譯

Debian / Ubuntu 可使用以下建置相依套件。原生檔案選擇器使用桌面的 XDG Portal。

```bash
sudo apt-get update
sudo apt-get install -y build-essential cmake pkg-config libudev-dev libfontconfig1-dev \
  libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libvulkan1
cargo run --locked
```

打包另裝 `desktop-file-utils`、`dpkg-dev`、`rpm` 和 `appimagetool`。CI 固定 appimagetool 1.9.1 和 type2-runtime 20251108，透過 `APPIMAGETOOL_RUNTIME_FILE` 指定已驗證的執行階段。

### udev 規則（必需）

Debian / Ubuntu 可建立 `/etc/udev/rules.d/99-lapower.rules`，向活動本機桌面工作階段授予 WITRN HID 與 POWER-Z Bulk / CDC 序列埠權限：

```udev
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0716", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0063", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0061", TAG+="uaccess"
SUBSYSTEM=="tty", ATTRS{idVendor}=="5fc9", TAG+="uaccess"
```

執行 `sudo udevadm control --reload-rules` 後重新插拔儀表再啟動應用。無 systemd-logind 桌面工作階段的環境請改用發行版裝置存取群組規則。

## macOS 自行編譯

安裝 Xcode 和 Command Line Tools 後執行 `cargo run --locked`。`cargo xtask dist` 以 macOS 12.0 為部署目標，檢查 Mach-O 架構、最低版本、應用程式中繼資料、ad-hoc 簽章與 DMG。Intel、Apple Silicon 和 macOS 12 的實際相容性須在對應機器上驗收。

## 外部溫度服務

laPower 支援**儀表自帶溫度**與**外部 TCP 溫度服務**兩種來源（WITRN 取自 HID 報告，POWER-Z 取自 ADC 快照）。

### 選擇溫度來源

在「監控」命令列展開 `溫度服務` 右側箭頭設定：

| 欄位 | 說明 | 預設 |
| --- | --- | --- |
| `來源` | `儀表` = 儀表溫度；`外部` = TCP 溫度服務 | `外部` |
| `IP` | 伺服器位址（僅 `外部` 可用） | `127.0.0.1` |
| `連接埠` | 伺服器連接埠（僅 `外部` 可用） | `1573` |

連線/中斷透過主按鈕操作，**連線期間不可切換來源**。`儀表` 源隨儀表中斷自動復位（前端在連線狀態變化時清除即時讀數並解鎖來源選擇）；`外部` TCP 工作階段獨立於儀表連線。接入後可在讀數卡、`顯示` 第四個 Y 軸及 CSV `Temp(°C)` 欄中使用。

### 協定與範例

極簡明文 TCP 協定（laPower 作為客戶端連入，無握手或心跳，每行一個攝氏度十進位數並以 `\n` 結尾，如 `25.125\n`）：

- **連線逾時 5 秒**（IPv4 優先於 IPv6）。
- **傳送間隔不限**：250 ms 讀逾時迴圈僅繼續等待而不主動斷線；支援 TCP 分片半行續接，單行超過 256 位元組依壞行丟棄至下一換行；服務端 EOF 觸發前端中斷狀態。

儲存庫內建無第三方相依套件的 Python 範例（[`temperature-example/network_server.py`](../../temperature-example/network_server.py) 與 [`temperature-example/network_client.py`](../../temperature-example/network_client.py)）：

```bash
python temperature-example/network_server.py
```

自建服務端範例核心（跨機存取請綁定 `0.0.0.0`）：

```python
import socket

server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("0.0.0.0", 1573))
server.listen(1)

conn, addr = server.accept()
while True:
    temperature = read_your_sensor()      # 傳回 float
    conn.sendall(f"{temperature}\n".encode())
```

### 故障排查

- **連線逾時**：檢查 IP、連接埠、跨機服務端是否綁定 `0.0.0.0` 及防火牆放行情況。
- **已連線但顯示 `—`**：確保僅傳送純數字加換行（LF/CRLF 均可），勿附帶單位或 JSON 包裝。
- **數值異常跳變**：檢查是否缺失換行符導致多筆資料拼接並超過 256 位元組被丟棄。
- **無法切換 `來源`**：先點擊 `溫度服務` 主按鈕中斷連線。

## 參與貢獻

1. Fork 儲存庫並建立分支。
2. 完成改動後執行對應範圍的核心質量檢查（`cargo xtask check`）。
3. 使用 rustfmt，維持資料處理及協定函式庫獨立於 GPUI。
4. 新增裝置型號或韌體前，須以實機樣本確認位元組結構與量程，並遵守[測試與迴歸邊界](#測試與迴歸邊界)。
