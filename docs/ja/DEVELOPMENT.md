[English](../en/DEVELOPMENT.md) | [简体中文](../DEVELOPMENT.md) | [繁體中文](../zh-TW/DEVELOPMENT.md) | **日本語**

← [README](../../README.ja.md) に戻る

# 開発とビルド

- [必要な環境](#必要な環境)
- [ビルドと実行](#ビルドと実行)
- [リリース手順](#リリース手順)
- [品質チェック](#品質チェック)
- [テストと回帰確認の範囲](#テストと回帰確認の範囲)
- [言語の選択](#言語の選択)
- [辞書の保守と翻訳チェック](#辞書の保守と翻訳チェック)
- [開発用プレビュー](#開発用プレビュー)
- [性能測定](#性能測定)
- [CI チェック](#ci-チェック)
- [Linux でのビルド](#linux-でのビルド)
- [macOS でのビルド](#macos-でのビルド)
- [外部温度サービス](#外部温度サービス)
- [貢献方法](#貢献方法)

## 必要な環境

Git、rustup、Rust stable、rustfmt、Clippy と各 OS のビルドツールを用意します。デスクトップアプリは GPUI 0.3.0 を使用し、依存バージョンは `Cargo.lock` に固定しています。3 つのプロトコルライブラリはいずれもワークスペースのルート `Cargo.toml` から `rust-version = "1.85"` を継承します。Windows 10/11 x64 では PowerShell 7、Rust GNU、Zig、Direct3D 11、Linux では X11 または Wayland とグラフィックスドライバー、macOS では Xcode と Command Line Tools が必要です。

## ビルドと実行

以下のコマンドはリポジトリのルートで実行します。Linux では先に[システム依存パッケージ](#linux-でのビルド)をインストールしてください。

```bash
git clone https://github.com/KHWLGH/laPower.git
cd laPower
```

### Zig を使った Windows x64 ビルド

Zig 0.17.1 と cargo-zigbuild 0.25.1 に PATH を通します。初回に Rust GNU ホストツールチェーンをインストールし、PowerShell を開くたびに 2 行目を実行します。

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --component clippy,rustfmt
. ./scripts/windows.ps1
```

`scripts/windows.ps1` が `zig cc` でローカルのアダプターを構築します。C/C++ のコンパイルと Rust のリンクには Zig、Windows リソースには `zig rc`、GPUI シェーダーにはシステムの D3DCompiler_47 を使用します。アダプターと Zig キャッシュの既定の保存先は `target/` です。1 回だけ実行する場合は `./scripts/windows.ps1 run --locked` または `./scripts/windows.ps1 xtask check` を使えます。

各 OS の準備ができたら、共通の Cargo コマンドを使います。

```bash
cargo fetch --locked
cargo run --locked
cargo build --locked --release -p lapower
cargo xtask --help
```

`app/src/desktop/mod.rs` がネイティブウィンドウを作成し、`app/build.rs` がアイコン一覧を生成します。辞書、既定の設定、アイコン、ライセンス文書はビルド時に組み込まれます。`LAPOWER_PROFILE_DIR` を指定すると、設定と背景をその下の `data/`、復元ファイルを `cache/` に分けて保存できます。

`cargo xtask dist` は実行中の OS 用のリリースバイナリと配布パッケージをビルドし、パッケージを `dist/packages/` に保存します。Windows のパッケージ作成には WiX 3.14（`candle.exe`、`light.exe`、WixUIExtension）と NSIS 3（`makensis.exe`）にも PATH を通します。

### クリーンアップの段階

PowerShell 7 から `./scripts/clean.ps1` を実行します。既定の `temp` は `output/` と `bench/results/` を削除します。`-Level incremental` はさらにクロスビルドを含む `target/` 内の debug と release の増分キャッシュも削除します。`-Level build` は既定の範囲に加え、`target/` と `dist/` 全体を対象とします。関連プロセスを閉じ、先に削除対象を確認してください。

```powershell
./scripts/clean.ps1 -Level build -DryRun
./scripts/clean.ps1 -Level build
```

削除の前にすべての対象とその親ディレクトリのリンクやジャンクション、Git インデックスを確認し、終了を待って失敗を報告します。外部の `CARGO_TARGET_DIR`、グローバルキャッシュ、アプリの復元データ、Git 管理下のファイルは保護されます。

### 実行時コンポーネント一覧

実行時依存、同梱リソース、ライセンス資料を変更したら `assets/third-party-components.json` と `assets/legal-notices.json` を再生成し、両方をコミットします。「このアプリについて」から必要なときに全文を読み込めます。

```bash
cargo xtask components
cargo xtask components --check
```

監査では `--locked --offline` で Cargo メタデータと 4 ターゲットの通常依存ツリーを取得し、ワークスペース内のパッケージ、開発用・ビルド用依存、手続き型マクロを除いた和集合を使います。本文はプロジェクトのライセンス、Cargo のソースキャッシュ、バージョンを固定した[補足資料](../../licenses/README.md)から取得します。ソースアーカイブからビルドする場合は、環境を用意して `cargo fetch --locked` で全ターゲットの依存ソースを取得します。権利表示と適用範囲は [COPYRIGHT](../../COPYRIGHT) を参照してください。

## リリース手順

開発中は `changelog/unreleased/zh-CN.md` のみを編集します。リリース前に重複を統合し利用者向け簡体字中国語を整理したうえで `en.md` を作成・手動校正します（文単位の厳密一致は不要、翻訳 API 不使用）。

```bash
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD --dry-run
cargo xtask release prepare X.Y.Z --date YYYY-MM-DD
cargo xtask release notes
cargo xtask showcase --output docs/screenshots
```

バージョンと日付を実際の値に置き換え、プレビューを確認します。両言語の草稿に本文があり、保存先が未作成であることが条件です。`prepare` は変更履歴を `changelog/<version>/` に保存し、ワークスペースのバージョン、ロックファイル、`CHANGELOG.md` を更新します。続いて `dist/release-notes.md` を生成し、草稿を初期化します。`release notes` は保存済みの本文からリリースノートを再生成します。

### リリース前の文書用スクリーンショット更新

変更履歴とバージョンを確定してから、上記コマンドでスクリーンショットを作成します。4 言語、2 テーマ、モニター・PD 分析・プロトコル制御・設定の 4 画面を組み合わせた 32 枚と、検出画面およびレポートの 40 枚、計 72 枚について、文言、テーマ、タイトルバー、見切れ、グラフ、バージョンを確認します。4 言語の README を更新し、`cargo xtask check` を実行してからコミットします。

### 文書の保守範囲

README・使用ガイド・開発ガイドは 4 言語（英・簡・繁・日）、アーキテクチャ・性能・crate README・変更履歴は英／簡体字の 2 言語で保守します（0.2.2 以前は簡体字のみ）。主要文書は同言語へリンクし、副次文書は繁体字から簡体字、日本語から英語へリンクして言語を明記します。翻訳ハッシュや文書専用 CI は設けません。

### 変更履歴へのリンク

各バージョンの本文は `changelog/<version>/` に置き、ルート `CHANGELOG.md` はアンカーを維持した索引とします。ノート内の相対リンクはファイル位置基準（例：`../../docs/en/USAGE.md`）で記述し、GitHub Release では該当タグへ固定されます。

### バージョンだけを設定する

`cargo xtask version` は現在のバージョンを検証して表示します。`cargo xtask version X.Y.Z` はルートの `Cargo.toml` と `Cargo.lock` のローカルパッケージを更新します。各メンバーは `version.workspace = true` でバージョンを継承します。

### 手動ビルドと初回検証

GitHub **Actions → CI → Run workflow** からブランチ／タグを選択すると品質チェック後に 4 対象をビルドできます（タグ指定でも Release 公開は行いません）：

| 対象 | Runner | Rust target | パッケージ |
| --- | --- | --- | --- |
| Windows x64 | `windows-2022` | `x86_64-pc-windows-gnu` | MSI、NSIS EXE（`_setup`）、ポータブル ZIP |
| Linux x64 | `ubuntu-22.04` | `x86_64-unknown-linux-gnu` | DEB、RPM、AppImage |
| macOS Intel | `macos-26-intel` | `x86_64-apple-darwin` | DMG |
| macOS Apple Silicon | `macos-26` | `aarch64-apple-darwin` | DMG |

全ターゲットのビルド成功後、`cargo xtask release verify` が 8 パッケージのファイル名、バージョン、サイズを確認して `SHA256SUMS` を生成します。ダウンロードした `release-packages` 内で `sha256sum -c SHA256SUMS` を実行します。ポータブル ZIP は展開して `laPower.exe` を起動すると通常のユーザーデータディレクトリを使います。Windows、両アーキテクチャの Mac、udev を設定した Linux の実機で確認してください。

### バージョンタグによる自動公開

公開時に限り、バージョンと一致する `vX.Y.Z` タグをプッシュします。同じ ref の CI は順番に実行されます。検証後、`GITHUB_TOKEN` でドラフトを作成し、全パッケージとチェックサムをアップロードし、リモートの状態、サイズ、SHA-256 を照合して公開します。失敗した場合はドラフトが残ります。再実行の対象は同一タグで想定した添付ファイルだけを含むドラフトです。Windows 版は未署名、macOS 版はアドホック署名で、Linux のデバイス権限は別途設定します。

## 品質チェック

```bash
cargo test --locked -p lapower-core
cargo test --locked -p lapower --lib
cargo test --locked -p xtask
cargo xtask check
```

`cargo xtask check` は書式、ワークスペース全体の Clippy（`--all-targets --all-features -- -D warnings`）、既定機能でのワークスペーステスト、バージョン、オフラインライセンス、ベンチマークの参照値を順に検証します。エラーが発生した時点で停止します。

`usbpd-parser` や `witrn-hid` の feature 境界変更時は CI の非既定組み合わせも実行してください：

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

## テストと回帰確認の範囲

- 通常の機能追加・削除・名称変更や UI レイアウト・スタイル・文言・選択肢の変更には原則回帰テストを追加しません。
- データ損失／破損、プロトコル互換、クラッシュ／デッドロック、セキュリティ、リリース不変条件、確認済み重大不具合に限りテストを追加します。
- 既存コアテストの拡張を優先し、小機能ごとにテストファイル・設計書・CI job を新設しません。
- 必要に応じて性能測定、ネイティブ画面の確認、実機での長時間テストを行います。

## 言語の選択

「設定 → 外観と言語 → 言語」でシステムに従う・简体中文・繁體中文・English・日本語を選択でき、接続・記録・データ・表示範囲・フィルター・選択メッセージを保持したまま即時反映・保存されます（設定リセットで自動モードへ復帰）。

Linux は `LC_ALL → LC_MESSAGES → LANG` の順で最初の非空値を使用し、Windows／macOS は OS 標準ロケール（GPUI は検出できない場合に英語を使用）を用います。地域より文字体系 `Hans`/`Hant` を優先し、それ以外は `CN`/`SG`・無地域 `zh` → 簡体字、`TW`/`HK`/`MO` → 繁体字、`ja` → 日本語、その他（`C`/`POSIX` 含む）→ 英語になります（大文字小文字・`_`・符号化・修飾子を正規化；手動選択を優先）。

```bash
LANG=en_US.UTF-8 ./laPower.AppImage
LC_ALL=ja_JP.UTF-8 ./laPower.AppImage
env -u LC_ALL LC_MESSAGES=zh_TW.UTF-8 LANG=en_US.UTF-8 ./laPower.AppImage
```

## 辞書の保守と翻訳チェック

`assets/locales/` の `en.json`、`zh-CN.json`、`zh-TW.json`、`ja.json` で意味に基づくキーと置換パラメーターを揃えます。`Preferences::t` と `Desktop::t` は未翻訳の項目に英語を使用します。`AppError` は `code`、`params`、任意の `detail` を保持します。エラー翻訳時には診断情報を残し、PD 規格名、生の応答、単位、ファイルのフィールドは互換性を保ちます。

## 開発用プレビュー

`tools/showcase/` は一時プロファイル、120 秒の模擬測定、PD 生フレーム、プロトコル検出用データを使います。`cargo xtask showcase` はサンプル用に `showcase` 機能を有効化し、既定で `output/showcase/<language>/` に保存します。Windows は非表示ウィンドウから Direct3D 11 で画像を読み取り、Linux と macOS は GPUI でオフスクリーン描画します。論理サイズは 1280 × 800 で PNG の寸法は表示倍率に従います。レポートにはアプリの描画処理を使用します。

```bash
cargo xtask showcase
cargo xtask showcase --language zh-CN,zh-TW,en,ja --theme light,dark --page record,pd,trigger,detection,settings
cargo xtask showcase --page report-image,report-long,report-video,protocol-report --output output/reports
```

カンマ区切りのフィルターを組み合わせて使えます。両テーマ、4 言語、900 × 600 のコンパクト表示、拡大縮小、PD 報文の選択、プロトコルの状態を確認します。ネイティブダイアログ、IME、言語検出、機器接続は対象 OS で検証してください。

## 性能測定

CPU、ネイティブウィンドウ、起動時間の測定結果は既定で `bench/results/` に保存されます。変更前に同じマシンで参照値を保存します。`--append` は模擬測定を追加して消費 ACK を検証します。手順と過去の測定値は[性能と制約（英語）](../en/PERFORMANCE.md)を参照してください。

```bash
cargo xtask bench --verify-baseline
cargo xtask bench --output bench/results/reference.json
cargo xtask bench --compare bench/results/reference.json
cargo xtask window --rapid
cargo xtask window --rapid --append
cargo xtask startup --runs 10
cargo bench --locked -p lapower --bench stream
```

## CI チェック

[CI ワークフロー](../../.github/workflows/ci.yml)の `validate` は Linux で主要なチェックを実行し、`desktop` は Windows と macOS を、`crate-features` はプロトコルライブラリの機能の組み合わせをテストします。手動実行とバージョンタグのプッシュで `package` と `package-summary` が動きます。`release` はバージョンタグのプッシュ時のみ実行します。

## Linux でのビルド

Debian / Ubuntu では次の依存パッケージをインストールします。ネイティブファイルダイアログはデスクトップの XDG ポータルを使います。

```bash
sudo apt-get update
sudo apt-get install -y build-essential cmake pkg-config libudev-dev libfontconfig1-dev \
  libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libvulkan1
cargo run --locked
```

パッケージの作成には `desktop-file-utils`、`dpkg-dev`、`rpm`、`appimagetool` も必要です。CI は appimagetool 1.9.1 と type2-runtime 20251108 を使用し、検証済みランタイムを `APPIMAGETOOL_RUNTIME_FILE` で指定します。

### udev ルール（必須）

Debian／Ubuntu で `/etc/udev/rules.d/99-lapower.rules` を作成し、アクティブなローカルセッションへ WITRN HID と POWER-Z Bulk／CDC シリアルアクセス権を付与します：

```udev
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0716", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0063", TAG+="uaccess"
SUBSYSTEM=="usb", ATTR{idVendor}=="5fc9", ATTR{idProduct}=="0061", TAG+="uaccess"
SUBSYSTEM=="tty", ATTRS{idVendor}=="5fc9", TAG+="uaccess"
```

`sudo udevadm control --reload-rules` を実行して計器を挿し直してください。非 systemd-logind 環境ではディストリビューションのデバイスグループ規則を使用してください。

## macOS でのビルド

Xcode と Command Line Tools をインストールして `cargo run --locked` を実行します。`cargo xtask dist` は macOS 12.0 を対象に、Mach-O のアーキテクチャ、最低 OS バージョン、アプリのメタデータ、アドホック署名、DMG を検証します。Intel Mac、Apple Silicon Mac、macOS 12 で実機確認を行ってください。

## 外部温度サービス

laPower は**計器内蔵センサー**または **TCP 接続の外部温度センサー**に対応します（WITRN は HID、POWER-Z は ADC スナップショットを使用）。

### 取得元の選択

`モニター` コマンドバーの `温度サービス` 右側矢印から設定します：

| 項目 | 説明 | 既定 |
| --- | --- | --- |
| `取得元` | `デバイス` = 計器センサー、`外部` = TCP サーバー | `外部` |
| `IP` | サーバーアドレス（`外部` のみ） | `127.0.0.1` |
| `ポート` | サーバーポート（`外部` のみ） | `1573` |

接続／切断は本体ボタンから行い、**接続中は取得元を変更できません**。`デバイス` は計器切断時にフロントエンドで自動リセットされ、`外部` TCP は独立して維持されます。取得値はカード、4 番目の Y 軸、CSV `Temp(°C)` 列に反映されます。

### プロトコルと例

最小限のプレーンテキスト TCP プロトコル（laPower がクライアント接続、ハンドシェイク／ハートビートなし、1 行に摂氏十進数 1 個＋ `\n`、例：`25.125\n`）：

- **接続タイムアウト 5 秒**（IPv4 優先）。
- **送信間隔自由**：250 ms 読み取りタイムアウトで切断せず待機を継続し、TCP 分割による部分行を保持、256 バイト超の行は次の改行まで破棄、サーバー EOF で切断通知します。

依存ライブラリ不要の Python 例を [`temperature-example/network_server.py`](../../temperature-example/network_server.py) と [`temperature-example/network_client.py`](../../temperature-example/network_client.py) に同梱しています：

```bash
python temperature-example/network_server.py
```

独自サーバー最小例（別ホストからは `0.0.0.0` にバインド）：

```python
import socket

server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("0.0.0.0", 1573))
server.listen(1)

conn, addr = server.accept()
while True:
    temperature = read_your_sensor()      # float を返す
    conn.sendall(f"{temperature}\n".encode())
```

### トラブルシューティング

- **接続タイムアウト**：IP・ポート・別ホスト時の `0.0.0.0` バインド・ファイアウォールを確認。
- **接続済みだが `—`**：単位や JSON を使わず数値＋改行（LF／CRLF）のみ送信。
- **値の異常ジャンプ**：改行漏れで 256 バイトを超過・破棄されていないか確認。
- **`取得元` を変更できない**：先に本体 `温度サービス` ボタンで切断。

## 貢献方法

1. リポジトリを Fork してブランチを作成します。
2. 変更後に主要な品質チェック（`cargo xtask check`）を実行します。
3. rustfmt に従い、データ処理とプロトコルライブラリは GPUI から独立させます。
4. 新機種・ファームウェア追加前に実機サンプルでバイト配置と範囲を確認し、[テストと回帰確認の範囲](#テストと回帰確認の範囲)に従ってください。
