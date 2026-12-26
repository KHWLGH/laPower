// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    lapower_lib::boot_timing::record_process_start();
    #[cfg(feature = "webview")]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--webview")
    {
        return lapower_lib::run_webview();
    }
    lapower_lib::run()
}
