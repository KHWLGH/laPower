// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Offline audit of the union of normal, non-proc-macro dependencies of each desktop target.
mod notices;
mod signatures;

use crate::{cargo, json_bytes, output, read_json, replace_files};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;

const TARGETS: [&str; 4] = [
    "x86_64-pc-windows-gnu",
    "x86_64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
];
const MAIN: &[(&str, &str)] = &[
    ("gpui", "componentDesktop"),
    ("rfd", "componentDialogs"),
    ("reqwest", "componentNetwork"),
    ("semver", "componentVersions"),
    ("serde", "componentSerialization"),
    ("serde_json", "componentSerialization"),
    ("hidapi", "componentHid"),
    ("nusb", "componentUsb"),
    ("serialport", "componentSerial"),
    ("encoding_rs", "componentEncoding"),
    ("aes", "componentCrypto"),
    ("chrono", "componentTime"),
    ("sys-locale", "componentLocale"),
    ("anyhow", "componentErrors"),
    ("thiserror", "componentErrors"),
];

#[derive(Deserialize)]
struct Metadata {
    workspace_members: BTreeSet<String>,
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    id: String,
    source: Option<String>,
    license: Option<String>,
    license_file: Option<PathBuf>,
    manifest_path: PathBuf,
}

impl Package {
    fn license(&self) -> Result<&str> {
        self.license
            .as_deref()
            .or_else(|| {
                self.license_file
                    .as_ref()
                    .map(|_| "LicenseRef-Cargo-license-file")
            })
            .with_context(|| format!("missing license for {}", self.id))
    }

    fn component(&self) -> Result<Value> {
        Ok(json!({"name":self.name, "version":self.version, "license":self.license()?}))
    }
}

fn runtime_packages() -> Result<Vec<Package>> {
    let metadata: Metadata = serde_json::from_str(&output(cargo().args([
        "metadata",
        "--locked",
        "--offline",
        "--format-version",
        "1",
    ]))?)?;
    let mut runtime = BTreeSet::new();
    for target in TARGETS {
        let tree = output(cargo().args([
            "tree",
            "--locked",
            "--offline",
            "--color",
            "never",
            "-p",
            "lapower",
            "--target",
            target,
            "--edges",
            "normal,no-proc-macro",
            "--prefix",
            "none",
            "--format",
            "{p}",
        ]))?;
        for identity in tree.lines() {
            let mut fields = identity.split_whitespace();
            let name = fields.next().context("missing Cargo package")?;
            let version = fields
                .next()
                .and_then(|s| s.strip_prefix('v'))
                .context("missing Cargo version")?;
            let mut matches = metadata
                .packages
                .iter()
                .filter(|p| p.name == name && p.version == version);
            let pkg = matches
                .next()
                .with_context(|| format!("unresolved Cargo package: {identity}"))?;
            ensure!(
                matches.next().is_none(),
                "ambiguous Cargo sources: {identity}"
            );
            if metadata.workspace_members.contains(&pkg.id) {
                continue;
            }
            runtime.insert(pkg.id.clone());
        }
    }
    let mut selected: Vec<_> = metadata
        .packages
        .into_iter()
        .filter(|p| runtime.contains(&p.id))
        .collect();
    selected.sort_by_cached_key(|p| (p.name.to_lowercase(), p.version.clone()));
    Ok(selected)
}

fn manifest(packages: &[Package]) -> Result<Value> {
    let icons = json!({"name":"Fluent System Icons","version":null,"license":"MIT"});
    let mut components = packages
        .iter()
        .map(Package::component)
        .collect::<Result<Vec<_>>>()?;
    components.push(icons.clone());
    components.sort_by_cached_key(|entry| entry["name"].as_str().unwrap().to_lowercase());
    let mut main = vec![icons];
    main[0]["purpose"] = "componentIcons".into();
    for &(name, purpose) in MAIN {
        let mut versions = Vec::new();
        let mut licenses = Vec::new();
        for pkg in packages.iter().filter(|p| p.name == name) {
            versions.push(pkg.version.as_str());
            let license = pkg.license()?;
            if !licenses.contains(&license) {
                licenses.push(license);
            }
        }
        ensure!(!versions.is_empty(), "expected runtime dependency {name}");
        main.push(json!({"name":name, "purpose":purpose, "version":versions.join(" / "), "license":licenses.join(" / ")}));
    }
    Ok(json!({"schemaVersion":1, "targets":TARGETS, "main":main, "components":components}))
}

pub fn run(check: bool) -> Result<()> {
    let packages = runtime_packages()?;
    let manifest = manifest(&packages)?;
    let materials = read_json("licenses/materials.json")?;
    let catalog = notices::collect(&packages, &manifest, &materials)?;
    let mut changes = Vec::new();
    for (path, expected) in [
        ("assets/third-party-components.json", &manifest),
        ("assets/legal-notices.json", &catalog),
    ] {
        if check {
            if &read_json(path)? != expected {
                bail!("stale {path}, regenerate with cargo xtask components");
            }
        } else {
            changes.push((PathBuf::from(path), json_bytes(expected)?));
        }
    }
    replace_files(changes)?;
    println!(
        "{} runtime components, {} unique legal texts, {} targets",
        manifest["components"].as_array().unwrap().len(),
        catalog["texts"].as_object().unwrap().len(),
        TARGETS.len()
    );
    Ok(())
}
