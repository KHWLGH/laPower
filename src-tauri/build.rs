// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Mirror of the exclusion in `scripts/build-dist.mjs`: those entries are never copied into `out/`,
/// so touching them must not read as "the frontend changed". Keep the two in sync.
fn shippable(name: &str) -> bool {
    !name.starts_with('.') && !name.ends_with(".d.ts")
}

/// (newest mtime, every shippable file) — one walk serves both the staleness check and the list of
/// paths cargo has to watch.
fn scan(dir: &Path) -> Option<(SystemTime, Vec<PathBuf>)> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut newest: Option<SystemTime> = None;
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !shippable(&name) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let path = entry.path();
        if meta.is_dir() {
            if let Some((sub_newest, sub_files)) = scan(&path) {
                if newest.is_none_or(|n| sub_newest > n) {
                    newest = Some(sub_newest);
                }
                files.extend(sub_files);
            }
        } else {
            files.push(path);
            if let Ok(mtime) = meta.modified() {
                if newest.is_none_or(|n| mtime > n) {
                    newest = Some(mtime);
                }
            }
        }
    }
    Some((newest?, files))
}

// Some recent Cargo versions add the package name before the fingerprint
// in OUT_DIR. tauri-build's GNU loader lookup assumes the older layout.
#[cfg(all(windows, target_env = "gnu", feature = "webview"))]
fn prepare_webview_loader(out: &Path) -> std::io::Result<()> {
    let Some(build) = out.ancestors().nth(3).filter(|p| p.ends_with("build")) else {
        return Ok(());
    };
    std::fs::create_dir_all(build.join("build"))?;
    let architecture = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => "x64",
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => return Ok(()),
    };
    let mut loaders = Vec::new();
    for entry in std::fs::read_dir(build.join("webview2-com-sys"))? {
        let path = entry?
            .path()
            .join("out")
            .join(architecture)
            .join("WebView2Loader.dll");
        if path.is_file() {
            loaders.push((path.metadata()?.modified()?, path));
        }
    }
    if let Some((_, loader)) = loaders.into_iter().max() {
        std::fs::copy(loader, build.parent().unwrap().join("WebView2Loader.dll"))?;
    }
    Ok(())
}

fn main() {
    // Windows resource compilation must run again when an icon is replaced.
    println!("cargo:rerun-if-changed=icons");
    let src = PathBuf::from("../src");
    let dist = PathBuf::from("../out");

    let src_scan = scan(&src);
    if let Some((_, files)) = &src_scan {
        // Without this, editing a stylesheet re-runs nothing: tauri-build only watches frontendDist,
        // so `generate_context!` would quietly embed the previous build's bytes.
        for path in files {
            println!(
                "cargo:rerun-if-changed={}",
                path.display().to_string().replace('\\', "/")
            );
        }
    }

    match (src_scan.map(|s| s.0), scan(&dist).map(|s| s.0)) {
        (Some(_), None) => panic!(
            "../out 不存在，但它是 tauri.conf.json 里的 frontendDist：generate_context! 会内嵌一个空目录。\n\
             ! 先跑 `npm run build` —— 只有 `cargo tauri dev|build` 会自动跑它，`cargo test|check|clippy` 不会。"
        ),
        (Some(src_newest), Some(dist_newest)) if src_newest > dist_newest => panic!(
            "../out 比 ../src 旧：编译进去的前端是上一版的字节（CSS 合并与 url() 重写都发生在那个构建步骤里）。\n\
             ! 先跑 `npm run build`，再重新编译。"
        ),
        _ => {}
    }

    // Both desktops use the same four dictionaries. Node runs at build time only.
    let dictionary = std::process::Command::new("node")
        .args([
            "--input-type=module",
            "-e",
            "import {dictionaries} from '../src/i18n.js'; \
             import {defaultSettings, defaultAutoPauseSettings} from '../src/state.js'; \
             const defaults = {...defaultSettings, autoPause:defaultAutoPauseSettings}; \
             process.stdout.write(JSON.stringify({dictionaries, defaults}));",
        ])
        .output()
        .expect("Node.js is required to build the native language catalog");
    assert!(
        dictionary.status.success(),
        "{}",
        String::from_utf8_lossy(&dictionary.stderr)
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("i18n.json"), dictionary.stdout).unwrap();
    let mut icons = Vec::new();
    for item in std::fs::read_dir(src.join("assets/fluent-icons")).unwrap() {
        let path = item.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "svg") {
            let name = path.file_stem().unwrap().to_str().unwrap();
            icons.push(format!(
                "({name:?}, include_bytes!({:?}) as &[u8]),",
                path.canonicalize().unwrap()
            ));
        }
    }
    icons.sort();
    std::fs::write(out.join("icons.rs"), format!("&[{}]", icons.join("\n"))).unwrap();
    #[cfg(all(windows, target_env = "gnu", feature = "webview"))]
    prepare_webview_loader(&out).expect("locate the WebView2 loader");
    #[cfg(feature = "webview")]
    // GPUI already embeds the process DPI and common-controls manifest.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest()),
    )
    .expect("build WebView resources");
    #[cfg(all(windows, not(feature = "webview")))]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        tauri_winres::WindowsResource::new()
            .set_icon("icons/icon.ico")
            .set("ProductName", "laPower")
            .compile()
            .expect("compile laPower icon and version resources");
    }
}
