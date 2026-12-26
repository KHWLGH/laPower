// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
use std::{env, fs, path::Path, process::Command};

fn windows_resources(out: &Path) {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.replace('.', ",");
    let rc = out.join("lapower.rc");
    let object = out.join("lapower.res.o");
    // GPUI provides the process manifest. Keep the icon and Explorer version
    // information on the desktop binary only.
    fs::write(
        &rc,
        format!(
            r#"
1 ICON "icons/icon.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "KHWLGH"
            VALUE "FileDescription", "laPower"
            VALUE "FileVersion", "{version}"
            VALUE "LegalCopyright", "Copyright (C) 2026 KHWLGH"
            VALUE "OriginalFilename", "lapower.exe"
            VALUE "ProductName", "laPower"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
        ),
    )
    .unwrap();
    let status = Command::new("zig")
        .args(["rc", "/:output-format", "coff", "/:target", "x86_64", "/fo"])
        .arg(&object)
        .arg("--")
        .arg(&rc)
        .status()
        .expect("run zig rc for Windows resources");
    assert!(status.success(), "zig rc failed: {status}");
    println!("cargo:rustc-link-arg-bin=lapower={}", object.display());
}

fn main() {
    let output = env::var_os("OUT_DIR").unwrap();
    let out = Path::new(&output);
    let source = "../assets/fluent-icons";
    println!("cargo:rerun-if-changed={source}");
    let mut icons = Vec::new();
    for item in fs::read_dir(source).unwrap() {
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
    fs::write(out.join("icons.rs"), format!("&[{}]", icons.join("\n"))).unwrap();

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources(out);
    }
}
