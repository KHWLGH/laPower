# SPDX-FileCopyrightText: 2026 KHWLGH
# SPDX-License-Identifier: GPL-3.0-only
# Dot-source once per shell, or pass Cargo arguments to this script directly.
function Initialize-LaPowerToolchain {
    $ErrorActionPreference = 'Stop'
    $root = Split-Path -Parent $PSScriptRoot
    $target = 'x86_64-pc-windows-gnu'
    $triple = rustc -vV
    if ($LASTEXITCODE -ne 0) { throw 'Install Rust using rustup.' }
    if ($triple -notcontains "host: $target") {
        $env:RUSTUP_TOOLCHAIN = "stable-$target"
        if ((rustc -vV) -notcontains "host: $target") { throw "Install stable-$target using rustup." }
    }
    $build = if ($env:CARGO_TARGET_DIR) { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($env:CARGO_TARGET_DIR) } else { Join-Path $root 'target' }
    if (!$env:ZIG_GLOBAL_CACHE_DIR) { $env:ZIG_GLOBAL_CACHE_DIR = Join-Path $build 'zig-cache' }
    if (!$env:CARGO_ZIGBUILD_CACHE_DIR) { $env:CARGO_ZIGBUILD_CACHE_DIR = Join-Path $build 'zigbuild-cache' }
    $zig = zig version
    if ($LASTEXITCODE -ne 0) { throw 'Cannot run Zig.' }
    $adapter = cargo-zigbuild --version
    if ($LASTEXITCODE -ne 0) { throw 'Cannot run cargo-zigbuild.' }
    $source = Join-Path $PSScriptRoot 'windows-tools.c'
    $key = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash.Substring(0, 16)
    $tools = Join-Path $build "zig-tools\$zig-$key"
    $required = @('zig-cc', 'zig-c++', 'zig-ar', 'zig-ranlib', 'dlltool', 'windres', 'gpui-fxc')
    $missing = @($required | Where-Object { !(Test-Path -LiteralPath (Join-Path $tools "$_.exe") -PathType Leaf) })
    if ($missing.Count -gt 0) {
        $stage = New-Item -ItemType Directory -Force -Path (Join-Path $build ('zig-tools\' + [guid]::NewGuid()))
        try {
            $cc = Join-Path $stage.FullName 'zig-cc.exe'
            zig cc -target x86_64-windows-gnu -Os -s -municode $source -o $cc -ld3dcompiler_47
            if ($LASTEXITCODE -ne 0) { throw 'Cannot compile Windows tool adapters.' }
            foreach ($name in $required | Where-Object { $_ -ne 'zig-cc' }) {
                Copy-Item -LiteralPath $cc -Destination (Join-Path $stage.FullName "$name.exe")
            }
            if (Test-Path -LiteralPath $tools -PathType Container) {
                foreach ($name in $missing) {
                    Copy-Item -LiteralPath (Join-Path $stage.FullName "$name.exe") -Destination (Join-Path $tools "$name.exe") -Force
                }
            } else {
                try {
                    [IO.Directory]::Move($stage.FullName, $tools)
                } catch {
                    if (!(Test-Path -LiteralPath $tools -PathType Container)) { throw }
                    foreach ($name in $required) {
                        $dest = Join-Path $tools "$name.exe"
                        if (!(Test-Path -LiteralPath $dest -PathType Leaf)) {
                            Copy-Item -LiteralPath (Join-Path $stage.FullName "$name.exe") -Destination $dest -Force
                        }
                    }
                }
            }
        } finally {
            if (Test-Path -LiteralPath $stage.FullName) {
                Get-ChildItem -LiteralPath $stage.FullName -File | Remove-Item -Force
                Remove-Item -LiteralPath $stage.FullName
            }
        }
    }
    $env:PATH = "$tools;" + (($env:PATH -split ';' | Where-Object { $_ -ne $tools }) -join ';')
    $env:CC_x86_64_pc_windows_gnu = Join-Path $tools 'zig-cc.exe'
    $env:CXX_x86_64_pc_windows_gnu = Join-Path $tools 'zig-c++.exe'
    $env:AR_x86_64_pc_windows_gnu = Join-Path $tools 'zig-ar.exe'
    $env:RANLIB_x86_64_pc_windows_gnu = Join-Path $tools 'zig-ranlib.exe'
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $env:CC_x86_64_pc_windows_gnu
    $env:GPUI_FXC_PATH = Join-Path $tools 'gpui-fxc.exe'
    Write-Host "laPower | $target | zig cc/rc $zig | $adapter"
}

Initialize-LaPowerToolchain
if ($args.Count) {
    cargo @args
    exit $LASTEXITCODE
}
