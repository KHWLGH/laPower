// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Publication is explicit. Retries may replace only the expected files in a matching draft.
use super::{read_notes, render, repository, verify, Asset, VERSION};
use crate::output;
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::env;
use std::io::Write;
use std::path::Path;
use std::process::Command;

fn api(endpoint: &str, method: &str, payload: Option<Value>) -> Result<Value> {
    let mut command = Command::new("gh");
    command.args(["api", endpoint, "--method", method]);
    let mut input;
    if let Some(payload) = payload {
        input = tempfile::NamedTempFile::new()?;
        serde_json::to_writer(&mut input, &payload)?;
        input.flush()?;
        command.arg("--input").arg(input.path());
    }
    let response = output(&mut command)?;
    if response.trim().is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_str(&response)?)
}

fn list(endpoint: &str) -> Result<Vec<Value>> {
    let pages: Vec<Vec<Value>> = serde_json::from_str(&output(Command::new("gh").args([
        "api",
        endpoint,
        "--paginate",
        "--slurp",
    ]))?)?;
    Ok(pages.into_iter().flatten().collect())
}

fn owned_draft(release: &Value, tag: &str, files: &[Asset], existing: &[Value]) -> Result<()> {
    ensure!(
        release["draft"] == true && release["tag_name"] == tag,
        "refusing to alter a published or unrelated release"
    );
    ensure!(
        existing
            .iter()
            .all(|remote| files.iter().any(|local| remote["name"] == local.name)),
        "draft contains unexpected assets"
    );
    Ok(())
}

fn verify_uploads(files: &[Asset], remote: &[Value]) -> Result<()> {
    ensure!(
        files.len() == remote.len()
            && files.iter().all(
                |file| remote.iter().any(|asset| asset["state"] == "uploaded"
                    && asset["name"] == file.name
                    && asset["size"] == file.size
                    && asset["digest"] == format!("sha256:{}", file.digest))
            ),
        "uploaded files do not match local packages, leaving draft"
    );
    Ok(())
}

pub(super) fn run(directory: &Path) -> Result<()> {
    let tag = format!("v{VERSION}");
    ensure!(
        env::var("GITHUB_REF_NAME")? == tag,
        "tag differs from package version"
    );
    let commit = env::var("GITHUB_SHA")?;
    ensure!(
        commit.len() == 40 && commit.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid release commit"
    );
    ensure!(
        env::var("GH_TOKEN")
            .or_else(|_| env::var("GITHUB_TOKEN"))
            .is_ok_and(|s| !s.is_empty()),
        "missing release token"
    );
    let repo = repository()?;
    let files = verify(directory, false)?;
    let body = render(VERSION, &read_notes(VERSION)?, &repo)?;
    let root = format!("repos/{repo}/releases");
    let draft = match list(&root)?.into_iter().find(|r| r["tag_name"] == tag) {
        Some(existing) => existing,
        None => api(
            &root,
            "POST",
            Some(json!({
                "tag_name":tag,"target_commitish":commit,"name":format!("laPower {tag}"),"body":body,
                "draft":true,"prerelease":false
            })),
        )?,
    };
    let id = draft["id"].as_u64().context("missing release id")?;
    let path = format!("{root}/{id}");
    let assets = format!("{path}/assets");
    let existing = list(&assets)?;
    owned_draft(&api(&path, "GET", None)?, &tag, &files, &existing)?;
    for old in existing {
        let asset_id = old["id"].as_u64().context("missing upload id")?;
        api(&format!("{root}/assets/{asset_id}"), "DELETE", None)?;
    }
    let mut upload = Command::new("gh");
    upload.args(["release", "upload", &tag, "--repo", &repo]);
    for asset in &files {
        upload.arg(directory.join(&asset.name));
    }
    crate::run(&mut upload)?;
    let uploaded = list(&assets)?;
    verify_uploads(&files, &uploaded)?;
    owned_draft(&api(&path, "GET", None)?, &tag, &files, &uploaded)?;
    let published = api(
        &path,
        "PATCH",
        Some(json!({
            "body":body,"draft":false,"prerelease":false,"make_latest":"true"
        })),
    )?;
    ensure!(
        published["draft"] == false && published["prerelease"] == false,
        "release still in draft or prerelease"
    );
    println!(
        "{}",
        published["html_url"]
            .as_str()
            .context("missing release URL")?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_preserve_public_releases_and_unrelated_draft_files() {
        let assets = [Asset {
            name: "app.zip".into(),
            size: 7,
            digest: "abcd".into(),
        }];
        let mut draft = json!({"tag_name":"v1","draft":true});
        let upload = json!({"name":"app.zip","state":"uploaded","size":7,"digest":"sha256:abcd"});
        assert!(owned_draft(&draft, "v1", &assets, &[json!({"name":"custom.zip"})]).is_err());
        assert!(owned_draft(&draft, "v1", &assets, std::slice::from_ref(&upload)).is_ok());
        draft["draft"] = false.into();
        assert!(owned_draft(&draft, "v1", &assets, &[]).is_err());
        assert!(verify_uploads(&assets, &[]).is_err());
        assert!(verify_uploads(&assets, std::slice::from_ref(&upload)).is_ok());
        for (key, value) in [
            ("digest", json!("sha256:wrong")),
            ("size", json!(8)),
            ("state", json!("new")),
        ] {
            let mut changed = upload.clone();
            changed[key] = value;
            assert!(verify_uploads(&assets, &[changed]).is_err());
        }
    }
}
