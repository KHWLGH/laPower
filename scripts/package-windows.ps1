# SPDX-License-Identifier: GPL-3.0-only
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Bundle,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidateSet('windows-x64')][string]$Platform
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$exe = Get-Item -LiteralPath $Executable
if ($exe.PSIsContainer -or !$exe.Length -or $exe.VersionInfo.ProductVersion -cne $Version) {
    throw 'Expected a Windows executable matching the workspace version.'
}
$base = Join-Path $Bundle "laPower_${Version}_$Platform"

$candle = (Get-Command candle.exe -CommandType Application | Select-Object -First 1).Source
$wix = Split-Path -Parent $candle
$object = Join-Path $Bundle 'installer.wixobj'
& $candle -nologo -arch x64 "-dVersion=$Version" "-dExecutable=$Executable" -out $object scripts/windows/installer.wxs
if ($LASTEXITCODE) { throw "candle failed with code $LASTEXITCODE" }
& (Join-Path $wix 'light.exe') -nologo -ext (Join-Path $wix 'WixUIExtension.dll') -spdb -out "$base.msi" $object
if ($LASTEXITCODE) { throw "light failed with code $LASTEXITCODE" }

makensis.exe /V2 /NOCD "/DVERSION=$Version" "/DEXECUTABLE=$Executable" "/DOUTPUT=${base}_setup.exe" scripts/windows/installer.nsi
if ($LASTEXITCODE) { throw "makensis failed with code $LASTEXITCODE" }

$zip = "${base}_portable.zip"
$stage = New-Item -ItemType Directory -Path (Join-Path $Bundle 'portable')
Copy-Item -LiteralPath $exe.FullName -Destination (Join-Path $stage.FullName 'laPower.exe')
Copy-Item -LiteralPath (Join-Path $repo 'LICENSE'), (Join-Path $repo 'LICENSE.LGPL-3.0'), (Join-Path $repo 'COPYRIGHT') -Destination $stage.FullName
$readme = @(
    'Windows x64 portable edition / Windows x64 免安装版',
    '',
    'Extract all files, then double-click laPower.exe.',
    'The native GPUI window uses Direct3D 11.',
    'App settings and cache use the existing Windows user data directories.',
    '',
    '解压全部文件后，双击 laPower.exe 启动。',
    'GPUI 原生窗口使用 Direct3D 11。',
    '应用设置和缓存沿用 Windows 用户数据目录。'
) -join [Environment]::NewLine
Set-Content -LiteralPath (Join-Path $stage.FullName 'README.txt') -Value $readme -Encoding utf8

$files = @(Get-ChildItem -File -LiteralPath $stage.FullName)
Compress-Archive -LiteralPath $files.FullName -DestinationPath $zip -CompressionLevel Optimal
$contents = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    $entry = $contents.GetEntry('laPower.exe')
    if ($contents.Entries.Count -ne $files.Count -or $null -eq $entry -or $entry.Length -ne $exe.Length) {
        throw 'The portable ZIP does not contain the expected Windows application and support files.'
    }
    $stream = $entry.Open()
    try {
        if ((Get-FileHash -InputStream $stream).Hash -ne (Get-FileHash -LiteralPath $exe.FullName).Hash) {
            throw 'The portable ZIP executable differs from the application build.'
        }
    } finally { $stream.Dispose() }
} finally { $contents.Dispose() }
