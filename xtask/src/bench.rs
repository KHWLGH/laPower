// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Keep timing out of CI. Verification still computes the full numerical and geometry reference.
mod compare;

use crate::{build, json_bytes, output, read_json, sha256, write_atomic};
use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn sources() -> Result<BTreeMap<String, String>> {
    fn visit(path: &Path, files: &mut BTreeMap<String, String>) -> Result<()> {
        if path.is_file() {
            files.insert(
                path.to_string_lossy().replace('\\', "/"),
                sha256(&fs::read(path)?),
            );
        } else {
            for item in fs::read_dir(path)? {
                let item = item?;
                if !item.file_type()?.is_symlink()
                    && !matches!(item.file_name().to_str(), Some("results" | "target"))
                {
                    visit(&item.path(), files)?;
                }
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    for path in [
        "Cargo.lock",
        "Cargo.toml",
        "app",
        "core",
        "crates",
        "assets",
        "bench",
        "xtask",
        "scripts",
        ".cargo",
    ] {
        visit(Path::new(path), &mut files)?;
    }
    Ok(files)
}

fn host() -> Value {
    let cpu = env::var("PROCESSOR_IDENTIFIER")
        .ok()
        .or_else(|| {
            fs::read_to_string("/proc/cpuinfo")
                .ok()?
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    (key.trim() == "model name").then(|| value.trim().to_owned())
                })
        })
        .or_else(|| output(Command::new("sysctl").args(["-n", "machdep.cpu.brand_string"])).ok());
    json!({
        "platform":env::consts::OS,"arch":env::consts::ARCH,
        "cpu":cpu, "logicalCpus":std::thread::available_parallelism().map_or(1, usize::from),
        "clock":"Rust Instant, milliseconds"
    })
}

fn sample_startup(exe: &Path) -> Result<Value> {
    let profile = tempfile::tempdir()?;
    let path = profile.path().join("boot-timing.json");
    let mut child = Command::new(exe)
        .env("LAPOWER_PROFILE_DIR", profile.path())
        .env("LAPOWER_BOOT_REPORT_DIR", profile.path())
        .spawn()?;
    let started = Instant::now();
    let result = (|| {
        while started.elapsed() < Duration::from_secs(15) {
            if path.is_file() {
                let report = read_json(&path)?;
                let stages = &report["stagesMs"];
                ensure!(
                    report["debugBuild"] == true
                        && stages["appReady"].is_u64()
                        && stages["nativeFrameReady"].is_u64()
                        && stages["devicesScanned"].is_u64(),
                    "incomplete GPUI startup report"
                );
                return Ok(stages.clone());
            }
            if let Some(status) = child.try_wait()? {
                bail!("application exited before appReady: {status}");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        bail!("timed out waiting for GPUI startup")
    })();
    if child.try_wait()?.is_none() {
        child.kill()?;
    }
    child.wait()?;
    result
}

fn startup(runs: usize, second: Option<&Path>) -> Result<Value> {
    ensure!(
        runs >= 2 && (second.is_none() || runs >= 4 && runs.is_multiple_of(2)),
        "use at least two launches per binary and complete pairs"
    );
    let binary = build("lapower", &["-p", "lapower", "--bin", "lapower"])?;
    let mut launches = Vec::new();
    let mut samples = [Vec::new(), Vec::new()];
    for i in 0..runs {
        let arm = usize::from(second.is_some() && matches!(i % 4, 1 | 2));
        let exe = if arm == 1 { second.unwrap() } else { &binary };
        let stages = sample_startup(exe)?;
        let ms = stages["appReady"].as_u64().unwrap();
        println!("launch {} arm {arm}: {ms} ms", i + 1);
        if i > usize::from(second.is_some()) {
            samples[arm].push(ms);
        }
        launches.push(json!({"arm":arm, "stagesMs":stages}));
    }
    let mut p50 = Vec::new();
    for arm in &mut samples[..1 + usize::from(second.is_some())] {
        arm.sort_unstable();
        p50.push(arm[(arm.len() - 1) / 2]);
    }
    println!("appReady p50, first launch per binary excluded: {p50:?} ms");
    Ok(json!({"launches":launches, "p50":p50, "exe":binary, "exeB":second}))
}

pub fn run(task: &str, args: &[String]) -> Result<()> {
    let mut output_path = None;
    let mut compare = None;
    let mut verify = false;
    let mut flags = Vec::new();
    let mut second = None;
    let mut runs = 10;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        match (task, flag.as_str()) {
            (_, "--output") => {
                output_path = Some(PathBuf::from(args.next().context("missing output path")?))
            }
            ("bench", "--verify-baseline") => verify = true,
            ("bench", "--compare") => {
                compare = Some(args.next().context("missing reference report")?)
            }
            ("window", "--rapid" | "--append") => flags.push(flag.as_str()),
            ("startup", "--runs") => runs = args.next().context("missing launch count")?.parse()?,
            ("startup", "--exe-b") => {
                second = Some(Path::new(args.next().context("missing second binary")?))
            }
            _ => bail!("unknown option {flag} for {task}"),
        }
    }
    ensure!(
        !verify || compare.is_none(),
        "cannot compare timings in verification mode"
    );
    let name = match task {
        "window" if flags.contains(&"--append") => "gpui-window-append",
        "window" => "gpui-window",
        "startup" => "startup",
        _ if verify => "verify",
        _ => "gpui",
    };
    let destination =
        output_path.unwrap_or_else(|| PathBuf::from(format!("bench/results/{name}.json")));
    let reference = compare.map(read_json).transpose()?;
    if let Some(origin) = compare {
        if destination.exists() {
            ensure!(
                destination.canonicalize()? != Path::new(origin).canonicalize()?,
                "choose an output distinct from the reference with --output"
            );
        }
    }
    let before = sources()?;
    let source_files: BTreeMap<_, _> = before
        .iter()
        .filter(|(path, _)| !path.starts_with("bench/"))
        .collect();
    let source_sha256 = sha256(&serde_json::to_vec(&source_files)?);
    let commit = output(Command::new("git").args(["rev-parse", "HEAD"])).ok();
    let worktree = output(Command::new("git").args(["status", "--short"])).ok();
    let captured_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let host = host();
    let rust = output(Command::new("rustc").arg("--version"))?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("measurements.json");
    let mut report = match task {
        "startup" => startup(runs, second)?,
        "window" => {
            let exe = build(
                "gpui-window",
                &[
                    "-p",
                    "lapower",
                    "--example",
                    "gpui-window",
                    "--features",
                    "bench-window",
                    "--release",
                ],
            )?;
            crate::run(Command::new(exe).args(&flags).arg("--output").arg(&path))?;
            let report = read_json(&path)?;
            let rapid = flags.contains(&"--rapid");
            ensure!(
                report["rapid"] == rapid
                    && report["append"] == flags.contains(&"--append")
                    && report["results"].as_array().map(Vec::len)
                        == Some(if rapid { 28 } else { 24 }),
                "incomplete window report"
            );
            report
        }
        _ => {
            let mut options = vec!["-p", "lapower-core", "--bench", "gpui"];
            if verify {
                flags.push("--verify-baseline");
            } else {
                options.push("--release");
            }
            let exe = build("gpui", &options)?;
            crate::run(Command::new(exe).args(&flags).arg("--output").arg(&path))?;
            read_json(&path)?
        }
    };
    ensure!(before == sources()?, "sources changed during measurement");
    report["source"] = json!({
        "commit": commit.as_deref().map(str::trim),
        "worktree": worktree.as_deref().map(str::trim_end),
        "capturedAt": captured_at,
        "sourceSha256": source_sha256,
        "files": before
    });
    report["sourceStable"] = true.into();
    report["environment"] = host;
    report["rust"] = rust.trim().into();
    write_atomic(&destination, &json_bytes(&report)?)?;
    println!("Saved {}", destination.display());
    if let Some(reference) = reference {
        compare::check(&reference, &report)?;
    }
    Ok(())
}
