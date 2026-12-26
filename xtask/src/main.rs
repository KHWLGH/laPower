// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
mod bench;
mod components;
mod release;

use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const USAGE: &str = "cargo xtask <command>
  check                                      run the workspace checks
  components [--check]                       generate or verify offline notices
  bench [--verify-baseline | --compare REF]  core data and timing benchmark
  window [--rapid] [--append]                interactive GPUI benchmark
  startup [--runs N] [--exe-b PATH]          isolated debug launches
  showcase [--language LANG] [--theme THEME] [--page NAME] [--output DIR]
  dist                                       build native packages for this host
  version [X.Y.Z]                            check or set the workspace version
  release prepare X.Y.Z --date YYYY-MM-DD [--dry-run]
  release notes | verify | publish
The benchmark commands accept --output PATH.";

fn main() -> Result<()> {
    env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())?;
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() || args == ["--help"] || args == ["-h"] {
        println!("{USAGE}");
        return Ok(());
    }
    let (task, args) = args.split_first().unwrap();
    match task.as_str() {
        "check" if args.is_empty() => check(),
        "dist" if args.is_empty() => release::package(),
        "showcase" => {
            let executable = build(
                "showcase",
                &[
                    "-p",
                    "lapower",
                    "--example",
                    "showcase",
                    "--features",
                    "showcase",
                ],
            )?;
            run(Command::new(executable).args(args))
        }
        "version" if args.len() <= 1 => release::version(args.first().map(String::as_str)),
        "release" => release::run(args),
        "bench" | "window" | "startup" => bench::run(task, args),
        "components" if args.is_empty() || args == ["--check"] => components::run(!args.is_empty()),
        _ => bail!("unknown task or options: {task} {args:?}"),
    }
}

fn check() -> Result<()> {
    run(cargo().args(["fmt", "--all", "--check"]))?;
    run(cargo().args([
        "clippy",
        "--workspace",
        "--all-targets",
        "--all-features",
        "--locked",
        "--",
        "-D",
        "warnings",
    ]))?;
    run(cargo().args(["test", "--workspace", "--locked"]))?;
    release::version(None)?;
    components::run(true)?;
    bench::run("bench", &["--verify-baseline".into()])
}

fn cargo() -> Command {
    Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

fn output(command: &mut Command) -> Result<String> {
    let result = command
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("cannot run {:?}", command.get_program()))?;
    ensure!(
        result.status.success(),
        "{:?} exited with {}",
        command.get_program(),
        result.status
    );
    Ok(String::from_utf8(result.stdout)?)
}

fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("cannot run {:?}", command.get_program()))?;
    ensure!(
        status.success(),
        "{:?} exited with {status}",
        command.get_program()
    );
    Ok(())
}

fn build(name: &str, options: &[&str]) -> Result<PathBuf> {
    let messages = output(
        cargo()
            .args([
                "build",
                "--locked",
                "--message-format=json-render-diagnostics",
            ])
            .args(options),
    )?;
    for line in messages.lines() {
        let artifact: Value = serde_json::from_str(line)?;
        if artifact["target"]["name"] == name {
            if let Some(executable) = artifact["executable"].as_str() {
                return Ok(executable.into());
            }
        }
    }
    bail!("Cargo did not produce {name}");
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_json(path: impl AsRef<Path>) -> Result<Value> {
    let path = path.as_ref();
    let content = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    Ok(serde_json::from_slice(&content)?)
}

fn json_bytes(value: &Value) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)
        .with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

// Stage and validate all inputs first. Restore earlier files on any failed replacement.
fn replace_files(changes: Vec<(PathBuf, Vec<u8>)>) -> Result<()> {
    let mut originals = Vec::new();
    for (path, _) in &changes {
        let previous = match fs::read(path) {
            Ok(data) => Some(data),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        originals.push(previous);
    }
    for (i, (path, bytes)) in changes.iter().enumerate() {
        if originals[i].as_ref() == Some(bytes) {
            continue;
        }
        if let Err(err) = write_atomic(path, bytes) {
            for ((path, bytes), saved) in changes[..i].iter().zip(&originals).rev() {
                let restore = match saved {
                    Some(old) if old == bytes => continue,
                    Some(old) => write_atomic(path, old),
                    None => fs::remove_file(path).map_err(Into::into),
                };
                if let Err(failure) = restore {
                    eprintln!("cannot restore {}: {failure:#}", path.display());
                }
            }
            return Err(err);
        }
    }
    Ok(())
}
