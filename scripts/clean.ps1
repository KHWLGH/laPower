#requires -Version 7.0
# SPDX-FileCopyrightText: 2026 KHWLGH
# SPDX-License-Identifier: GPL-3.0-only
# Run outside Cargo so Windows can release every executable in target/.
[CmdletBinding()]
param(
    [ValidateSet('temp', 'incremental', 'build')][string]$Level = 'temp',
    [switch]$DryRun
)

$ErrorActionPreference = 'Stop'
$root = Get-Item -Force -LiteralPath (Split-Path -Parent $PSScriptRoot)
$checkout = git -C $root.FullName rev-parse --show-toplevel
if ($LASTEXITCODE -ne 0 -or !$checkout -or
    [IO.Path]::GetRelativePath($root.FullName, $checkout) -ne '.' -or
    ($root.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'The cleanup script must be in scripts/ in a Git checkout.'
}

function Get-OutputDirectory([string]$Relative) {
    $path = $root.FullName
    foreach ($name in $Relative.Split('/')) {
        if (!$name -or $name -in '.', '..' -or [IO.Path]::IsPathRooted($name)) {
            throw "Invalid output path $Relative"
        }
        $path = Join-Path $path $name
        try {
            $entry = Get-Item -LiteralPath $path -Force
        } catch [System.Management.Automation.ItemNotFoundException] {
            return $null
        }
        if (!$entry.PSIsContainer -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Expected a directory without links or junctions at $path"
        }
    }
    if ([IO.Path]::GetRelativePath($root.FullName,$entry.FullName).Replace('\','/') -ne $Relative) {
        throw "Unexpected output directory $path"
    }
    return $entry
}

$targets = @('output', 'bench/results')
if ($Level -eq 'build') {
    $targets += 'dist', 'target'
} elseif ($Level -eq 'incremental') {
    $target = Get-OutputDirectory 'target'
    if ($target) {
        $profiles = @('debug', 'release')
        $roots = @('target')
        foreach ($child in (Get-ChildItem -LiteralPath $target.FullName -Force)) {
            if ($child.Name -notin $profiles -and ($child.PSIsContainer -or $child.LinkType)) {
                $roots += "target/$($child.Name)"
            }
        }
        foreach ($folder in $roots) {
            foreach ($profileName in $profiles) {
                $targets += "$folder/$profileName/incremental"
            }
        }
    }
}

# Validate the entire set, including tracked paths missing from the worktree.
$tracked = (git -C $root.FullName ls-files --cached -z) -join [Environment]::NewLine
if ($LASTEXITCODE -ne 0) { throw 'Could not inspect the Git index.' }
$files = $tracked.Split([char]0, [StringSplitOptions]::RemoveEmptyEntries)
$present = foreach ($relative in $targets) {
    $dir = Get-OutputDirectory $relative
    foreach ($file in $files) {
        if ($file -eq $relative -or $file.StartsWith("$relative/", [StringComparison]::OrdinalIgnoreCase) -or
            $relative.StartsWith("$file/", [StringComparison]::OrdinalIgnoreCase)) {
            throw "Refusing to clean $relative because Git tracks $file"
        }
    }
    if ($dir) { $relative }
}

if ($DryRun) {
    foreach ($relative in $present) { Write-Output "Would remove $relative" }
    return
}

$failures = @()
foreach ($relative in $present) {
    try {
        $dir = Get-OutputDirectory $relative
        if ($dir) {
            # DirectoryInfo.Delete unlinks nested directory links without traversing them.
            $dir.Delete($true)
            Write-Output "Removed $relative"
        }
    } catch {
        $failures += "$relative - $_"
    }
}
if ($failures.Count) { throw ($failures -join [Environment]::NewLine) }
