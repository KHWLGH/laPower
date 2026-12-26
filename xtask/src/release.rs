// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
mod package;
mod publish;
pub use package::package;

use crate::{output, replace_files, sha256, write_atomic};
use anyhow::{bail, ensure, Context, Result};
use regex::Regex;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use toml_edit::{value, DocumentMut};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const LANGUAGES: [&str; 2] = ["en", "zh-CN"];
const NOTES: &str = "dist/release-notes.md";
const ARCHIVES: &[(&str, &[&str])] = &[
    ("windows-x64", &[".msi", "_setup.exe", "_portable.zip"]),
    ("linux-x64", &[".deb", ".rpm", ".AppImage"]),
    ("macos-x64", &[".dmg"]),
    ("macos-arm64", &[".dmg"]),
];

fn valid_version(version: &str) -> Result<()> {
    ensure!(
        Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")?.is_match(version),
        "expected X.Y.Z: {version:?}"
    );
    Ok(())
}

fn version_changes(new: &str) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    valid_version(new)?;
    let mut manifest = fs::read_to_string("Cargo.toml")?.parse::<DocumentMut>()?;
    let current = manifest["workspace"]["package"]["version"]
        .as_str()
        .context("missing workspace version")?;
    ensure!(current == VERSION, "version changed, rebuild xtask");
    let mut members = BTreeSet::new();
    for member in manifest["workspace"]["members"]
        .as_array()
        .context("missing members")?
    {
        let path =
            Path::new(member.as_str().context("expected workspace path")?).join("Cargo.toml");
        let member = fs::read_to_string(&path)?.parse::<DocumentMut>()?;
        let package = &member["package"];
        ensure!(
            package["version"]
                .get("workspace")
                .and_then(|v| v.as_bool())
                == Some(true),
            "{} must inherit version.workspace",
            path.display()
        );
        let name = package["name"]
            .as_str()
            .context("missing workspace package name")?;
        ensure!(
            members.insert(name.to_owned()),
            "duplicate workspace package {name}"
        );
    }
    let mut lock = fs::read_to_string("Cargo.lock")?.parse::<DocumentMut>()?;
    for package in lock["package"]
        .as_array_of_tables_mut()
        .context("missing lock entries")?
        .iter_mut()
    {
        if package.contains_key("source") {
            continue;
        }
        let name = package["name"].as_str().context("missing package name")?;
        ensure!(
            members.remove(name),
            "unexpected local package {name} in Cargo.lock"
        );
        ensure!(
            package["version"].as_str() == Some(current),
            "stale version for {name}"
        );
        package["version"] = value(new);
    }
    ensure!(
        members.is_empty(),
        "missing local packages in lock: {members:?}"
    );
    manifest["workspace"]["package"]["version"] = value(new);
    Ok(vec![
        ("Cargo.toml".into(), manifest.to_string().into_bytes()),
        ("Cargo.lock".into(), lock.to_string().into_bytes()),
    ])
}

pub fn version(new: Option<&str>) -> Result<()> {
    let target = new.unwrap_or(VERSION);
    let edits = version_changes(target)?;
    if target != VERSION {
        replace_files(edits)?;
    }
    println!("{target}");
    Ok(())
}

fn repository() -> Result<String> {
    let name = match env::var("GITHUB_REPOSITORY") {
        Ok(name) => name,
        Err(_) => {
            let remote = output(Command::new("git").args(["remote", "get-url", "origin"]))?;
            let url = remote.trim().trim_end_matches('/').trim_end_matches(".git");
            [
                "https://github.com/",
                "http://github.com/",
                "git@github.com:",
                "ssh://git@github.com/",
            ]
            .iter()
            .find_map(|prefix| url.strip_prefix(prefix))
            .context("set GITHUB_REPOSITORY=owner/name")?
            .to_owned()
        }
    };
    ensure!(
        Regex::new(r"^[a-zA-Z0-9_][a-zA-Z0-9_.-]*/[a-zA-Z0-9_.-]+$")?.is_match(&name),
        "invalid GitHub repository"
    );
    Ok(name)
}

fn body(text: &str, language: &str) -> Result<String> {
    let normalized = text.replace("\r\n", "\n");
    let text = normalized.trim();
    let body = if text.starts_with("# ") {
        text.split_once('\n').map_or("", |(_, rest)| rest.trim())
    } else {
        text
    };
    let visible = Regex::new(r"(?ms)<!--.*?-->|^#{1,6}[^\n]*$")?.replace_all(body, "");
    ensure!(!visible.trim().is_empty(), "empty changelog for {language}");
    Ok(body.to_owned())
}

fn read_notes(version: &str) -> Result<[String; 2]> {
    let mut texts = [String::new(), String::new()];
    for (text, lang) in texts.iter_mut().zip(LANGUAGES) {
        let path = format!("changelog/{version}/{lang}.md");
        *text = body(
            &fs::read_to_string(&path).with_context(|| format!("read {path}"))?,
            lang,
        )?;
    }
    Ok(texts)
}

fn tagged(text: &str, version: &str, lang: &str, base: &str) -> Result<String> {
    let links = Regex::new(r"\]\(([^\s)]+)([^)]*)\)")?;
    Ok(links
        .replace_all(text, |caps: &regex::Captures<'_>| {
            let target = &caps[1];
            if target.starts_with('/') || target.contains(':') {
                return caps[0].to_owned();
            }
            let mut parts = vec!["changelog", version];
            let anchor;
            let target = if target.starts_with('#') {
                anchor = format!("{lang}.md{target}");
                anchor.as_str()
            } else {
                target
            };
            for part in target.split('/') {
                match part {
                    ".." => {
                        parts.pop();
                    }
                    "." | "" => (),
                    _ => parts.push(part),
                }
            }
            format!("]({base}{}{})", parts.join("/"), &caps[2])
        })
        .into_owned())
}

fn render(version: &str, [en, zh]: &[String; 2], repo: &str) -> Result<String> {
    valid_version(version)?;
    let base = format!("https://github.com/{repo}/blob/v{version}/");
    let archives = format!("https://github.com/{repo}/archive/refs/tags/v{version}");
    let english = tagged(en, version, "en", &base)?;
    let chinese = tagged(zh, version, "zh-CN", &base)?;
    Ok(format!(
        include_str!("release/notes.md"),
        english = english,
        chinese = chinese,
        base = base,
        archives = archives,
        version = version
    ))
}

fn prepare(new: &str, date: &str, dry_run: bool) -> Result<()> {
    let mut changes = version_changes(new)?;
    let parsed = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")?;
    ensure!(parsed.to_string() == date, "expected YYYY-MM-DD");
    let destination = Path::new("changelog").join(new);
    ensure!(
        !destination.try_exists()?,
        "{} already exists",
        destination.display()
    );
    let notes = read_notes("unreleased")?;
    let preview = render(new, &notes, &repository()?)?;
    let index = fs::read_to_string("CHANGELOG.md")?;
    let (start, history) = index
        .split_once("<!-- releases:start -->")
        .context("missing release index start")?;
    let (entries, end) = history
        .split_once("<!-- releases:end -->")
        .context("missing release index end")?;
    let (draft, previous) = entries
        .trim()
        .split_once("\n## [")
        .context("missing release history")?;
    ensure!(draft.starts_with("## [Unreleased]"), "missing draft index");
    let index = format!("{start}<!-- releases:start -->\n\n{}\n\n## [{new}] - {date}\n\n[English](changelog/{new}/en.md) · [简体中文](changelog/{new}/zh-CN.md)\n\n## [{}\n\n<!-- releases:end -->{end}",draft.trim(),previous.trim_end());
    for (lang, text) in LANGUAGES.iter().zip(&notes) {
        changes.push((
            destination.join(format!("{lang}.md")),
            format!("# {new} - {date}\n\n{text}\n").into_bytes(),
        ));
    }
    changes.push(("CHANGELOG.md".into(), index.into_bytes()));
    changes.push((NOTES.into(), preview.as_bytes().to_vec()));
    for lang in LANGUAGES {
        changes.push((
            format!("changelog/unreleased/{lang}.md").into(),
            b"# Unreleased\n".to_vec(),
        ));
    }
    for (path, _) in &changes {
        println!("{}", path.display());
    }
    println!("{preview}");
    if !dry_run {
        fs::create_dir(&destination)?;
        if let Err(error) = replace_files(changes) {
            let _ = fs::remove_dir(destination);
            return Err(error);
        }
    }
    Ok(())
}

#[derive(Debug)]
struct Asset {
    name: String,
    size: u64,
    digest: String,
}

fn fingerprint(path: &Path) -> Result<Asset> {
    let info = path.symlink_metadata()?;
    ensure!(
        info.is_file() && info.len() > 0,
        "invalid release file {}",
        path.display()
    );
    Ok(Asset {
        name: path.file_name().unwrap().to_string_lossy().into_owned(),
        size: info.len(),
        digest: sha256(&fs::read(path)?),
    })
}

fn package_names(platform: Option<&str>) -> BTreeSet<String> {
    ARCHIVES
        .iter()
        .filter(|(id, _)| platform.is_none_or(|name| *id == name))
        .flat_map(|(id, extensions)| {
            extensions
                .iter()
                .map(move |suffix| format!("laPower_{VERSION}_{id}{suffix}"))
        })
        .collect()
}

fn verify(directory: &Path, write_checksums: bool) -> Result<Vec<Asset>> {
    let expected = package_names(None);
    let actual = fs::read_dir(directory)?
        .map(|item| Ok(item?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<BTreeSet<_>>>()?;
    let checksums = directory.join("SHA256SUMS");
    let mut packages = actual;
    packages.remove("SHA256SUMS");
    ensure!(
        expected == packages,
        "release requires exactly {expected:?}, found {packages:?}"
    );
    let mut assets = Vec::new();
    let mut sums = String::new();
    for name in expected {
        let asset = fingerprint(&directory.join(&name))?;
        sums.push_str(&format!("{}  {name}\n", asset.digest));
        assets.push(asset);
    }
    if write_checksums {
        write_atomic(&checksums, sums.as_bytes())?;
    }
    ensure!(
        fs::read_to_string(&checksums)? == sums,
        "package checksums do not match"
    );
    assets.push(fingerprint(&checksums)?);
    Ok(assets)
}

pub fn run(args: &[String]) -> Result<()> {
    let directory = Path::new("dist/packages");
    match args {
        [cmd] if cmd == "notes" => {
            let notes = render(VERSION, &read_notes(VERSION)?, &repository()?)?;
            write_atomic(Path::new(NOTES), notes.as_bytes())
        }
        [cmd, new, date_arg, date, flags @ ..] if cmd == "prepare" && date_arg == "--date"
            && (flags.is_empty() || flags == ["--dry-run"]) => prepare(new, date, !flags.is_empty()),
        [cmd] if cmd == "verify" => {
            for asset in verify(directory,true)? {
                println!("{}",asset.name);
            }
            Ok(())
        }
        [cmd] if cmd == "publish" => publish::run(directory),
        _ => bail!("usage: cargo xtask release notes|verify|publish|prepare X.Y.Z --date YYYY-MM-DD [--dry-run]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_package_set_and_unchanged_bytes_are_required_for_publication() -> Result<()> {
        let stage = tempfile::tempdir()?;
        let directory = stage.path();
        let names = package_names(None);
        assert_eq!(names.len(), 8);
        for name in &names {
            fs::write(directory.join(name), name)?;
        }
        assert_eq!(verify(directory, true)?.len(), 9);
        assert_eq!(verify(directory, false)?.len(), 9);
        let package = directory.join(names.first().unwrap());
        fs::write(&package, b"changed")?;
        assert!(verify(directory, false).is_err());
        fs::write(&package, [])?;
        assert!(verify(directory, true).is_err());
        fs::remove_file(&package)?;
        assert!(verify(directory, true).is_err());
        fs::write(&package, b"restored")?;
        fs::write(directory.join("unknown.zip"), b"extra")?;
        assert!(verify(directory, true).is_err());
        Ok(())
    }

    #[test]
    fn release_notes_require_content_and_pin_relative_links_to_the_tag() -> Result<()> {
        for invalid in ["1.0", "1.2.3-rc", "01.2.3", "../1.2.3"] {
            assert!(valid_version(invalid).is_err());
        }
        assert!(body("# Unreleased\n\n## Changes\n<!-- draft -->", "en").is_err());
        let note = body("# Unreleased\r\n\r\n[Guide](../../docs/USAGE.md#csv) [Here](#part) [Web](https://example.org)", "en")?;
        let linked = tagged(&note, "1.2.3", "en", "v1.2.3/")?;
        assert_eq!(linked, "[Guide](v1.2.3/docs/USAGE.md#csv) [Here](v1.2.3/changelog/1.2.3/en.md#part) [Web](https://example.org)");
        Ok(())
    }
}
