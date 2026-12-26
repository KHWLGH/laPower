// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Only collect files produced by this invocation, never cached installers.
use super::{package_names, version_changes, VERSION};
use crate::{build, replace_files, run};
use anyhow::{bail, ensure, Context, Result};
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

pub fn package() -> Result<()> {
    version_changes(VERSION)?;
    let (id, script) = match (env::consts::OS, env::consts::ARCH) {
        ("windows", "x86_64") if cfg!(target_env = "gnu") => ("windows-x64", "scripts/package-windows.ps1"),
        ("linux", "x86_64") => ("linux-x64", "scripts/package-linux.sh"),
        ("macos", "x86_64") => ("macos-x64", "scripts/package-macos.sh"),
        ("macos", "aarch64") => ("macos-arm64", "scripts/package-macos.sh"),
        (os, arch) => bail!("unsupported package target {os}/{arch}. On Windows use ./scripts/windows.ps1 xtask dist"),
    };

    if cfg!(target_os = "macos") {
        env::set_var("MACOSX_DEPLOYMENT_TARGET", "12.0");
    }
    let binary = build(
        "lapower",
        &["--release", "-p", "lapower", "--bin", "lapower"],
    )?;
    let dist = env::current_dir()?.join("dist");
    fs::create_dir_all(&dist)?;
    let stage = tempfile::Builder::new()
        .prefix("package-")
        .tempdir_in(&dist)?;
    let mut command = if cfg!(windows) {
        let mut ps = Command::new("pwsh");
        ps.args(["-NoProfile", "-NonInteractive", "-File"]);
        ps
    } else {
        Command::new("bash")
    };
    run(command
        .arg(script)
        .arg(&binary)
        .arg(stage.path())
        .arg(VERSION)
        .arg(id))?;

    let mut files = Vec::new();
    for name in package_names(Some(id)) {
        let path = stage.path().join(&name);
        let info = path
            .symlink_metadata()
            .with_context(|| format!("missing package {name}"))?;
        ensure!(info.is_file() && info.len() > 0, "invalid package {name}");
        files.push((Path::new("dist/packages").join(name), fs::read(path)?));
    }
    ensure!(!files.is_empty(), "unknown package target {id}");
    replace_files(files)?;
    for name in package_names(Some(id)) {
        #[cfg(unix)]
        if name.ends_with(".AppImage") {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                dist.join("packages").join(&name),
                fs::Permissions::from_mode(0o755),
            )?;
        }
        println!("dist/packages/{name}");
    }
    Ok(())
}
