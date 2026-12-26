# SPDX-License-Identifier: GPL-3.0-or-later
#
# Windows Installer package from a Windows release archive (docs/operations/packaging.md#windows-installer):
#
#     powershell -ExecutionPolicy Bypass -File scripts/build-msi.ps1 <artifact.zip> [-OutDir <directory>]
#
# Repacks the files of the portable archive, so both hold the same program; nothing is compiled.
# scripts/build-windows.ps1 calls it after building the archive. Needs the .NET runtime (6 or later);
# the WiX command is downloaded once from nuget.org, pinned by SHA-256, and installed nowhere.

param([Parameter(Mandatory = $true)][string]$Archive, [string]$OutDir)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$repo = Split-Path -Parent $PSScriptRoot
$packaging = Join-Path $repo 'packaging\windows'
$Archive = (Resolve-Path -LiteralPath $Archive).Path
if (-not $OutDir) { $OutDir = Split-Path -Parent $Archive }
$wixVersion = '5.0.2'
$wixSha256 = 'F30EF0C74E2A986126539C5780BE93AC24E8136EAF723B1937B26272703AE173'

$cache = if ($env:SWR_BUILD_WORK) { Join-Path $env:SWR_BUILD_WORK 'tools' } else { Join-Path $repo 'target\packaging-tools' }
New-Item -ItemType Directory -Force -Path $cache, $OutDir | Out-Null
$package = Join-Path $cache "wix-$wixVersion.zip"
if (-not (Test-Path -LiteralPath $package) -or (Get-FileHash -LiteralPath $package).Hash -ne $wixSha256) {
    Invoke-WebRequest -UseBasicParsing -OutFile $package `
        -Uri "https://api.nuget.org/v3-flatcontainer/wix/$wixVersion/wix.$wixVersion.nupkg"
    if ((Get-FileHash -LiteralPath $package).Hash -ne $wixSha256) { throw 'build-msi.ps1: checksum mismatch of WiX' }
}

$work = Join-Path ([IO.Path]::GetTempPath()) ("swr-msi-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    # Extracted for each run from the verified file, so nothing left by another program is executed.
    Expand-Archive -LiteralPath $package -DestinationPath "$work\wix"
    $wix = "$work\wix\tools\net6.0\any\wix.dll"
    Expand-Archive -LiteralPath $Archive -DestinationPath "$work\stage"
    $stage = @(Get-ChildItem -LiteralPath "$work\stage" -Directory)
    if ($stage.Count -ne 1) { throw 'build-msi.ps1: unexpected contents of the archive' }
    $stage = $stage[0]
    if ($stage.Name -notmatch '^satwebreceiver-(\d+)\.(\d+)\.(\d+)\.(\d+)-windows-x86_64$') {
        throw "build-msi.ps1: not a Windows release archive: $($stage.Name)"
    }
    $full = "$($Matches[1]).$($Matches[2]).$($Matches[3]).$($Matches[4])"
    # The limits of Windows Installer: 255, 255 and 65535.
    if ([int]$Matches[1] -gt 255 -or [int]$Matches[2] -gt 255 -or [int]$Matches[4] -gt 65535) {
        throw "build-msi.ps1: Windows Installer cannot express the version $full"
    }
    $msi = Join-Path $OutDir "$($stage.Name).msi"
    & dotnet $wix build (Join-Path $packaging 'satwebreceiver.wxs') -arch x64 -o $msi -pdbtype none `
        -intermediatefolder "$work\obj" -d "FullVersion=$full" -d "MsiVersion=$($Matches[1]).$($Matches[2]).$($Matches[4])" `
        -d "StageDir=$($stage.FullName)" -d "PackagingDir=$packaging" `
        -d "BrandingDir=$(Join-Path $repo 'branding\app')"
    if ($LASTEXITCODE -ne 0) { throw "build-msi.ps1: wix build failed with exit code $LASTEXITCODE" }
    # The consistency rules of Windows Installer (the lint of an MSI).
    & dotnet $wix msi validate $msi -intermediatefolder "$work\validate"
    if ($LASTEXITCODE -ne 0) { throw "build-msi.ps1: validation failed with exit code $LASTEXITCODE" }
    $hash = (Get-FileHash -LiteralPath $msi).Hash.ToLower()
    "$hash  $(Split-Path -Leaf $msi)`n" | Set-Content -Encoding ascii -NoNewline "$msi.sha256"
    Write-Host "Installer:       $msi"
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force
}
