// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use super::{signatures, Package};
use crate::sha256;
use anyhow::{bail, ensure, Context, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const PROJECT: &[(&str, &str, &str)] = &[
    ("copyright", "Copyright and licensing", "COPYRIGHT"),
    ("gpl-3.0", "GNU General Public License v3.0", "LICENSE"),
    (
        "lgpl-3.0",
        "GNU Lesser General Public License v3.0",
        "LICENSE.LGPL-3.0",
    ),
];

type Texts = BTreeMap<String, String>;
static PATTERNS: LazyLock<BTreeMap<&str, Regex>> = LazyLock::new(|| {
    signatures::PATTERNS
        .iter()
        .map(|&(term, pattern)| (term, Regex::new(pattern).unwrap()))
        .collect()
});

fn inside(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        relative.is_relative(),
        "absolute notice path {}",
        relative.display()
    );
    let absolute = root
        .join(relative)
        .canonicalize()
        .with_context(|| format!("resolve {}", relative.display()))?;
    ensure!(
        absolute.starts_with(root.canonicalize()?),
        "notice outside {}",
        root.display()
    );
    Ok(absolute)
}

fn text(root: &Path, path: &str) -> Result<String> {
    Ok(fs::read_to_string(inside(root, Path::new(path))?)?.replace("\r\n", "\n"))
}

fn document(texts: &mut Texts, path: &str, content: String, origin: Option<&str>) -> Result<Value> {
    ensure!(!content.trim().is_empty(), "empty legal notice: {path}");
    let id = sha256(content.as_bytes());
    let mut doc = json!({"path":path, "textId":id});
    if let Some(origin) = origin {
        doc["origin"] = origin.into();
    }
    texts.entry(id).or_insert(content);
    Ok(doc)
}

fn discover(root: &Path, directory: &Path, paths: &mut BTreeSet<String>) -> Result<()> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:licen[cs]e|copying|copyright|notice|unlicense)(?:[._-]|$)").unwrap()
    });
    for item in fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        let relative = path
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        let name = item.file_name().to_string_lossy().to_ascii_lowercase();
        let kind = item.file_type()?;
        if kind.is_dir() {
            if matches!(
                name.as_str(),
                "test"
                    | "tests"
                    | "examples"
                    | "example"
                    | "benches"
                    | "fuzz"
                    | "doc"
                    | "docs"
                    | ".git"
            ) {
                continue;
            }
            discover(root, &path, paths)?;
        } else if kind.is_file()
            && NAME.is_match(&name)
            && !matches!(
                name.rsplit('.').next(),
                Some("rs" | "c" | "h" | "cpp" | "js" | "json" | "spdx")
            )
        {
            paths.insert(relative);
        }
    }
    Ok(())
}

fn crate_documents(pkg: &Package, texts: &mut Texts) -> Result<Vec<Value>> {
    let root = pkg.manifest_path.parent().context("missing crate root")?;
    let mut paths = BTreeSet::new();
    if let Some(path) = &pkg.license_file {
        let relative = if path.is_absolute() {
            path.strip_prefix(root)?
        } else {
            path
        };
        paths.insert(relative.to_string_lossy().replace('\\', "/"));
    }
    discover(root, root, &mut paths)?;
    let source = pkg.source.as_deref().context("undeclared Cargo source")?;
    let mut docs = Vec::new();
    for path in paths {
        let name = format!("{}@{}/{path}", pkg.name, pkg.version);
        let content = text(root, &path)?;
        docs.push(document(
            texts,
            &format!("cargo/{name}"),
            content,
            Some(&format!("{source}#{name}")),
        )?);
    }
    Ok(docs)
}

fn field<'a>(entry: &'a Value, key: &str) -> Result<&'a str> {
    entry[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("missing {key} in notice material"))
}

fn supplemental(entry: &Value, texts: &mut Texts, docs: &mut Vec<Value>) -> Result<()> {
    let root = Path::new(".");
    let name = field(entry, "name")?;
    let mut notes = Vec::new();
    for doc in entry["documents"].as_array().context("missing documents")? {
        let path = field(doc, "path")?;
        let origin = field(doc, "origin")?;
        field(doc, "revision")?;
        field(doc, "upstreamPath")?;
        let content = text(root, path)?;
        ensure!(
            sha256(content.as_bytes()) == field(doc, "sha256")?,
            "notice hash mismatch: {path}"
        );
        if let Some(snapshot) = doc.get("sourceSnapshot") {
            let bytes = fs::read(inside(root, Path::new(field(snapshot, "path")?))?)?;
            ensure!(
                sha256(&bytes) == field(snapshot, "sha256")?,
                "source evidence mismatch: {path}"
            );
        }
        docs.push(document(texts, path, content, Some(origin))?);
        if let Some(note) = doc["note"].as_str() {
            notes.push(format!("{path}: {note}"));
        }
    }
    if entry.get("note").is_none() && notes.is_empty() && entry.get("review").is_none() {
        return Ok(());
    }
    let version = field(entry, "version")?;
    let source = field(entry, "source")?;
    let mut lines = vec![
        "Project review note (not an upstream license)".into(),
        "项目审核说明（非上游许可证）".into(),
        String::new(),
        format!("Component: {name} {version}"),
        format!("Cargo source: {source}"),
    ];
    if let Some(review) = entry.get("review") {
        lines.push(format!("Review: {}", field(review, "kind")?));
        lines.push(format!("Reason: {}", field(review, "reason")?));
        lines.push(format!(
            "Selected supplied alternative: {}",
            field(review, "selectedLicense")?
        ));
    }
    if let Some(note) = entry["note"].as_str() {
        lines.extend([String::new(), note.to_owned()]);
    }
    if !notes.is_empty() {
        lines.push(String::new());
        lines.extend(notes);
    }
    if let Some(evidence) = entry["review"]["evidence"].as_array() {
        lines.extend([String::new(), "Evidence:".into()]);
        for item in evidence {
            lines.push(item.as_str().context("invalid review evidence")?.to_owned());
        }
    }
    lines.extend([String::new(), "The upstream license expression is retained without modification. This note does not grant additional rights.".into(), String::new()]);
    docs.push(document(
        texts,
        &format!("review/{name}@{version}.txt"),
        lines.join("\n"),
        None,
    )?);
    Ok(())
}

fn coverage(
    component: &Value,
    docs: &[Value],
    texts: &Texts,
    supplemental: Option<&Value>,
) -> Result<()> {
    let name = field(component, "name")?;
    let mut license = field(component, "license")?;
    ensure!(
        !docs.is_empty(),
        "missing actual license documents for {name}"
    );
    if license == "LicenseRef-Cargo-license-file" {
        return Ok(());
    }
    if let Some(review) = supplemental.and_then(|s| s.get("review")) {
        let selected = field(review, "selectedLicense")?;
        ensure!(
            field(review, "kind")? == "selected-upstream-alternative"
                && !license.contains("AND")
                && !license.contains("WITH")
                && license.split(" OR ").any(|term| term == selected),
            "invalid license selection for {name}"
        );
        license = selected;
    }
    let originals: Vec<_> = docs
        .iter()
        .filter(|doc| !doc["path"].as_str().unwrap().starts_with("review/"))
        .map(|doc| &texts[doc["textId"].as_str().unwrap()])
        .collect();
    let folded: Vec<_> = originals
        .iter()
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect();
    for term in license.split([' ', '(', ')', '/']) {
        if matches!(term, "" | "AND" | "OR" | "WITH") {
            continue;
        }
        let Some(pattern) = PATTERNS.get(term) else {
            bail!("unreviewed license {term} for {name}")
        };
        let covered = folded.iter().zip(&originals).any(|(s, raw)| {
            pattern.is_match(s)
                && (term != "GPL-3.0-only"
                    || (0..=17).all(|n| {
                        raw.lines()
                            .any(|line| line.trim_start().starts_with(&format!("{n}. ")))
                    }))
        });
        ensure!(
            covered,
            "missing complete {term} license in a single document for {name}"
        );
    }
    Ok(())
}

pub(super) fn collect(packages: &[Package], manifest: &Value, materials: &Value) -> Result<Value> {
    ensure!(
        materials["schemaVersion"] == 1,
        "unsupported license material format"
    );
    let mut texts = Texts::new();
    let mut project = Vec::new();
    for &(id, title, path) in PROJECT {
        let mut doc = document(&mut texts, path, text(Path::new("."), path)?, None)?;
        doc["id"] = id.into();
        doc["title"] = title.into();
        project.push(doc);
    }
    let mut pinned = materials["packages"]
        .as_array()
        .context("missing package notices")?
        .clone();
    pinned.extend_from_slice(
        materials["assets"]
            .as_array()
            .context("missing asset notices")?,
    );
    let mut components = Vec::new();
    for entry in manifest["components"].as_array().unwrap() {
        let pkg = packages
            .iter()
            .find(|p| entry["name"] == p.name && entry["version"] == p.version);
        let mut docs = if let Some(pkg) = pkg {
            crate_documents(pkg, &mut texts)?
        } else {
            Vec::new()
        };
        let supplement = pinned
            .iter()
            .position(|item| {
                entry["name"] == item["name"]
                    && entry["version"] == item["version"]
                    && item["source"].as_str() == pkg.and_then(|p| p.source.as_deref())
            })
            .map(|i| pinned.swap_remove(i));
        if let Some(material) = &supplement {
            supplemental(material, &mut texts, &mut docs)?;
        }
        coverage(entry, &docs, &texts, supplement.as_ref())?;
        let mut component = entry.clone();
        component["documents"] = docs.into();
        components.push(component);
    }
    if let Some(extra) = pinned.first() {
        bail!(
            "unused notice material: {} {}",
            extra["name"],
            extra["version"]
        );
    }
    Ok(json!({"schemaVersion":1,
        "project":{"copyright":"Copyright (C) 2026 KHWLGH", "documents":project},
        "components":components, "texts":texts}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_or_partial_terms_cannot_replace_an_upstream_document() -> Result<()> {
        let mut texts = Texts::new();
        let license = include_str!("../../../licenses/authorities/MIT.txt").to_owned();
        let component = json!({"name":"example", "license":"MIT"});
        let review = document(&mut texts, "review/context.txt", license.clone(), None)?;
        let partial = document(&mut texts, "LICENSE", "MIT License".to_owned(), None)?;
        assert!(coverage(&component, &[review, partial], &texts, None).is_err());
        let docs = [document(&mut texts, "LICENSE", license, None)?];
        coverage(&component, &docs, &texts, None)?;
        let both = json!({"name":"example", "license":"MIT AND Apache-2.0"});
        assert!(coverage(&both, &docs, &texts, None).is_err());
        Ok(())
    }

    #[test]
    fn pinned_documents_and_source_snapshots_must_match_the_recorded_hashes() -> Result<()> {
        let tmp = tempfile::tempdir_in(".")?;
        let path = tmp.path().join("LICENSE");
        let relative = path.strip_prefix(std::env::current_dir()?)?;
        fs::write(&path, "license\r\n")?;
        let mut entry = json!({
            "name":"example",
            "documents":[{
                "path":relative,"origin":"source","revision":"1","upstreamPath":"LICENSE",
                "sha256":sha256(b"license\n"),
                "sourceSnapshot":{"path":relative,"sha256":sha256(b"license\r\n")}
            }]
        });
        let check = |entry: &Value| supplemental(entry, &mut Texts::new(), &mut Vec::new());
        check(&entry)?;
        entry["documents"][0]["sourceSnapshot"]["sha256"] = "wrong".into();
        assert!(check(&entry).is_err());
        entry["documents"][0]
            .as_object_mut()
            .unwrap()
            .remove("sourceSnapshot");
        fs::write(&path, "edited")?;
        assert!(check(&entry).is_err());
        Ok(())
    }
}
