# SPDX-License-Identifier: GPL-3.0-or-later
#
# One command for the Windows release artifact (docs/development/release-artifacts.md#windows-x86_64):
#
#     powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1
#
# Needs git, tar.exe, Node.js 24, Rust (rustup) and the Visual Studio Build Tools with the C++
# workload. It builds what is committed (git archive of SWR_BUILD_COMMIT, default HEAD), never the
# working tree. It writes the portable archive, the installer (scripts/build-msi.ps1, which needs the
# .NET runtime) and the sources of the libraries. Environment:
#     SWR_BUILD_NUMBER  build number (ADR-012); default: scripts/next-build-number.py of this host.
#     SWR_BUILD_COMMIT  commit to build; default HEAD.
#     SWR_BUILD_WORK    work directory (sources, caches); default target\release-windows
#     SWR_OUT_DIR       where the artifacts are written; default <work>\out
#     CARGO_BUILD_JOBS  parallel compile jobs; default: every core.

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$rustVersion = '1.100.0'
$features = 'driver-airspy,driver-rtlsdr'
# The tar of Windows: a GNU tar earlier on PATH reads "C:" as a remote host.
$tar = Join-Path $env:SystemRoot 'System32\tar.exe'

function Invoke-Checked([string]$what) {
    if ($LASTEXITCODE -ne 0) { throw "build-windows.ps1: $what failed with exit code $LASTEXITCODE" }
}

$commit = if ($env:SWR_BUILD_COMMIT) { $env:SWR_BUILD_COMMIT } else { 'HEAD' }
$commit = (& git -C $repo rev-parse --verify "$commit^{commit}").Trim()
Invoke-Checked 'git rev-parse'
$commitDate = (& git -C $repo log -1 --format=%cI $commit).Trim()
$commitTime = [DateTimeOffset]::Parse($commitDate).UtcDateTime

$number = $env:SWR_BUILD_NUMBER
if (-not $number) {
    $number = (& python (Join-Path $repo 'scripts/next-build-number.py')).Trim()
    Invoke-Checked 'next-build-number.py'
}
if ($number -notmatch '^\d+$') { throw "build-windows.ps1: SWR_BUILD_NUMBER is not a number: $number" }

$work = if ($env:SWR_BUILD_WORK) { $env:SWR_BUILD_WORK } else { Join-Path $repo 'target\release-windows' }
$out = if ($env:SWR_OUT_DIR) { $env:SWR_OUT_DIR } else { Join-Path $work 'out' }
$sources = Join-Path $work 'sources'
$src = Join-Path $work 'src'
$native = Join-Path $work 'native'
$stageRoot = Join-Path $work 'stage'
foreach ($dir in $src, $native, $stageRoot) {
    if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
}
New-Item -ItemType Directory -Force -Path $sources, $src, $native, $stageRoot, $out | Out-Null

# Sources of this commit (LF line ends whatever the configuration of the checkout).
$archive = Join-Path $work 'src.tar'
& git -C $repo -c core.autocrlf=false -c core.eol=lf archive -o $archive $commit
Invoke-Checked 'git archive'
& $tar -xf $archive -C $src
Invoke-Checked 'extracting the sources'
Remove-Item -LiteralPath $archive
$version = ([regex]::Match((Get-Content -Raw (Join-Path $src 'Cargo.toml')), '(?ms)^\[workspace\.package\].*?^version = "([^"]+)"')).Groups[1].Value
if (-not $version) { throw 'build-windows.ps1: no version in Cargo.toml' }
$name = "satwebreceiver-$version.$number-windows-x86_64"

# Pinned native sources; changing a version means changing its checksum here and third-party.md.
function Get-Source([string]$file, [string]$sha256, [string]$url) {
    $path = Join-Path $sources $file
    if (-not (Test-Path -LiteralPath $path) -or (Get-FileHash -LiteralPath $path).Hash -ne $sha256) {
        Invoke-WebRequest -Uri $url -OutFile $path -UseBasicParsing -UserAgent 'curl/8'
        if ((Get-FileHash -LiteralPath $path).Hash -ne $sha256) { throw "build-windows.ps1: checksum mismatch for $url" }
    }
}
Get-Source 'libusb.tar.bz2' '5977FC950F8D1395CCEA9BD48C06B3F808FD3C2C961B44B0C2E6E29FC3A70A85' `
    'https://github.com/libusb/libusb/releases/download/v1.0.29/libusb-1.0.29.tar.bz2'
Get-Source 'airspy.tar.gz' 'FCCA23911C9A9DA71CEBEFFEBA708C59D1D6401EEC6EB2DD73CAE35B8EA3C613' `
    'https://github.com/airspy/airspyone_host/archive/refs/tags/v1.0.10.tar.gz'
Get-Source 'rtlsdr.tar.gz' '53D070B234507BD0EAA25EE2EC7B4E69D93A038CCF970C1390AD84162D3DA5E1' `
    'https://github.com/rtlsdrblog/rtl-sdr-blog/archive/aed0ea19f3a273370a13c9009b96313c75d54c7b.tar.gz'
Get-Source 'pthreads4w.zip' 'B81136EFFB7185C77601FE2E0E6AC19BD996912E4814CEBDD3010B0FAC9E259B' `
    'https://sourceforge.net/projects/pthreads4w/files/pthreads4w-code-v3.0.0.zip/download'

function Expand-Source([string]$file, [string]$into) {
    $dir = Join-Path $native $into
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    & $tar -xf (Join-Path $sources $file) -C $dir --strip-components=1
    Invoke-Checked "extracting $file"
    $dir
}
$libusb = Expand-Source 'libusb.tar.bz2' 'libusb'
$airspy = Expand-Source 'airspy.tar.gz' 'airspy'
$rtlsdr = Expand-Source 'rtlsdr.tar.gz' 'rtlsdr'
$pthread = Expand-Source 'pthreads4w.zip' 'pthreads'

# The compiler environment of the newest Visual Studio with the C++ tools.
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $vs) { throw 'build-windows.ps1: no Visual Studio C++ tools' }
$vcvars = Join-Path $vs 'VC\Auxiliary\Build\vcvars64.bat'
foreach ($line in (& cmd.exe /d /s /c "`"$vcvars`" >nul && set")) {
    if ($line -match '^([^=]+)=(.*)$') { Set-Item -Path "env:$($Matches[1])" -Value $Matches[2] }
}
Invoke-Checked 'vcvars64.bat'

# Every library is compiled with the static C runtime (/MT), so no Visual C++ redistributable is
# needed, and /Brepro removes the build-dependent stamps of the PE files.
$bin = Join-Path $native 'bin'
New-Item -ItemType Directory -Force -Path $bin | Out-Null
$common = @('/nologo', '/O2', '/MT', '/W1', '/LD', '/Brepro', '/D_CRT_SECURE_NO_WARNINGS')
function Build-Dll([string]$dll, [string]$dir, [string[]]$units, [string[]]$options, [string[]]$link) {
    $obj = Join-Path $native "obj-$dll"
    New-Item -ItemType Directory -Force -Path $obj | Out-Null
    Push-Location $dir
    try {
        & cl.exe @common @options @units "/Fo$obj\" "/Fe$bin\$dll.dll" /link /Brepro "/IMPLIB:$bin\$dll.lib" @link
        Invoke-Checked "compiling $dll"
    } finally { Pop-Location }
}

$usb = Join-Path $libusb 'libusb'
Build-Dll 'libusb-1.0' $usb @(
    'core.c', 'descriptor.c', 'hotplug.c', 'io.c', 'strerror.c', 'sync.c', 'os\events_windows.c',
    'os\threads_windows.c', 'os\windows_common.c', 'os\windows_usbdk.c', 'os\windows_winusb.c') `
    @("/I$libusb\msvc", "/I$usb", "/I$usb\os") @("/DEF:$usb\libusb-1.0.def", 'advapi32.lib')

Build-Dll 'pthreadVC3' $pthread @('pthread.c') `
    @('/D__PTW32_BUILD_INLINED', '/D__PTW32_BUILD', '/D__PTW32_CLEANUP_C', '/DHAVE_CONFIG_H', '/I.') @('advapi32.lib')

$air = Join-Path $airspy 'libairspy\src'
Build-Dll 'airspy' $air @('airspy.c', 'iqconverter_float.c', 'iqconverter_int16.c') `
    @("/I$air", "/I$usb", "/I$pthread", '/D__PTW32_CLEANUP_C') @("$bin\libusb-1.0.lib", "$bin\pthreadVC3.lib")

Build-Dll 'rtlsdr' (Join-Path $rtlsdr 'src') @(
    'librtlsdr.c', 'tuner_e4k.c', 'tuner_fc0012.c', 'tuner_fc0013.c', 'tuner_fc2580.c', 'tuner_r82xx.c') `
    @("/I$rtlsdr\include", "/I$usb", '/Drtlsdr_EXPORTS') @("$bin\libusb-1.0.lib")

# The web interface, then the licence files of the packages that end up in it.
$web = Join-Path $src 'frontend'
$webLicenses = Join-Path $work 'web-licenses'
if (Test-Path -LiteralPath $webLicenses) { Remove-Item -LiteralPath $webLicenses -Recurse -Force }
Push-Location $web
try {
    & npm.cmd ci --no-audit --no-fund
    Invoke-Checked 'npm ci'
    & npm.cmd run build
    Invoke-Checked 'npm run build'
    foreach ($dir in (& npm.cmd ls --omit=dev --all --parseable | Select-Object -Skip 1 | Sort-Object -Unique)) {
        $to = Join-Path $webLicenses ($dir -replace '^.*?node_modules[\\/]', '')
        New-Item -ItemType Directory -Force -Path $to | Out-Null
        Get-ChildItem -LiteralPath $dir -File | Where-Object { $_.Name -match 'licen[sc]e' } |
            Copy-Item -Destination $to
    }
} finally { Pop-Location }

# The application. --target keeps RUSTFLAGS away from the build scripts. DEPENDENTLOADFLAG 0xA00
# limits the libraries the program loads at start to its own directory and System32.
$env:SWR_BUILD_NUMBER = $number
$env:SWR_BUILD_COMMIT = $commit
# The embedded web files carry this time instead of the time of the build.
$env:SOURCE_DATE_EPOCH = [string][DateTimeOffset]::new($commitTime, [TimeSpan]::Zero).ToUnixTimeSeconds()
$env:SWR_AIRSPY_LIB_DIR = $bin
$env:SWR_RTLSDR_LIB_DIR = $bin
$env:RUSTFLAGS = '-C target-feature=+crt-static -C link-arg=/Brepro -C link-arg=/DEPENDENTLOADFLAG:0xA00'
$env:CARGO_TARGET_DIR = Join-Path $work 'target'
$env:RUSTUP_TOOLCHAIN = $rustVersion
& rustup toolchain install $rustVersion --profile minimal
Invoke-Checked 'installing the toolchain'
Push-Location $src
try {
    & cargo build --release --locked --target $target -p satwebreceiver --features $features
    Invoke-Checked 'cargo build'

    $stage = Join-Path $stageRoot $name
    New-Item -ItemType Directory -Force -Path $stage, "$stage\licenses\native", "$stage\licenses\rust" | Out-Null
    Copy-Item "$env:CARGO_TARGET_DIR\$target\release\satwebreceiver.exe" $stage
    Copy-Item "$bin\libusb-1.0.dll", "$bin\pthreadVC3.dll", "$bin\airspy.dll", "$bin\rtlsdr.dll" $stage
    Copy-Item "$src\LICENSE", "$src\THIRD-PARTY-NOTICES.md" "$stage\licenses"
    Copy-Item "$libusb\COPYING" "$stage\licenses\native\libusb-COPYING"
    Copy-Item "$airspy\libairspy\LICENSE.md" "$stage\licenses\native\libairspy-LICENSE.md"
    Copy-Item "$rtlsdr\COPYING" "$stage\licenses\native\rtl-sdr-blog-COPYING"
    Copy-Item "$pthread\LICENSE" "$stage\licenses\native\pthreads4w-LICENSE"
    Copy-Item "$pthread\NOTICE" "$stage\licenses\native\pthreads4w-NOTICE"
    Copy-Item (Join-Path $repo 'packaging\windows\README.txt') "$stage\README.txt"
    Copy-Item $webLicenses "$stage\licenses\web" -Recurse

    # Licence files of every Rust crate linked into the program.
    $index = @('crate version ; licence expression ; files')
    $registry = Join-Path $(if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }) 'registry\src'
    $tree = & cargo tree --locked -p satwebreceiver --features $features --target $target -e normal --prefix none --format '{p};{l}'
    Invoke-Checked 'cargo tree'
    foreach ($line in ($tree | ForEach-Object { $_ -replace ' \(\*\)$', '' } | Sort-Object -Unique)) {
        $package, $licence = $line -split ';', 2
        $crate, $crateVersion, $rest = $package -split ' ', 3
        if ($rest -match '\(.*[\\/].*\)') { continue } # a crate of this project
        $crateVersion = $crateVersion -replace '^v', ''
        $files = @()
        foreach ($dir in Get-ChildItem -LiteralPath $registry -Directory) {
            $crateDir = Join-Path $dir.FullName "$crate-$crateVersion"
            if (-not (Test-Path -LiteralPath $crateDir)) { continue }
            foreach ($file in Get-ChildItem -LiteralPath $crateDir -File | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)' }) {
                $to = "$stage\licenses\rust\$crate-$crateVersion"
                New-Item -ItemType Directory -Force -Path $to | Out-Null
                Copy-Item -LiteralPath $file.FullName $to
                $files += $file.Name
            }
        }
        $list = if ($files) { $files -join ' ' } else { 'none in the package' }
        $index += "$crate $crateVersion ; $licence ; $list"
    }
    $index | Set-Content -Encoding ascii "$stage\licenses\rust\INDEX.txt"
} finally { Pop-Location }

# Check: only Windows itself and the bundled files may be needed.
$bundled = @('libusb-1.0.dll', 'pthreadVC3.dll', 'airspy.dll', 'rtlsdr.dll')
$needed = @()
foreach ($file in @('satwebreceiver.exe') + $bundled) {
    $imports = & dumpbin.exe /nologo /dependents "$stage\$file" | ForEach-Object { $_.Trim() } |
        Where-Object { $_ -match '^\S+\.dll$' }
    Invoke-Checked "dumpbin $file"
    foreach ($dll in $imports) {
        if ($bundled -notcontains $dll -and $dll -match '^(msvcr|vcruntime|msvcp)\d') {
            throw "build-windows.ps1: $file needs the redistributable $dll"
        }
        if ($bundled -notcontains $dll -and $dll -notmatch '^api-ms-' -and -not (Test-Path "$env:SystemRoot\System32\$dll")) {
            throw "build-windows.ps1: $file needs $dll, which is neither bundled nor part of Windows"
        }
    }
    if ($file -eq 'satwebreceiver.exe') { $needed = $imports }
}
foreach ($dll in 'airspy.dll', 'rtlsdr.dll') {
    if ($needed -notcontains $dll) { throw "build-windows.ps1: the program does not link $dll" }
}

$sourceNames = 'libusb.tar.bz2', 'airspy.tar.gz', 'rtlsdr.tar.gz', 'pthreads4w.zip'
$info = @(
    "name=$name", "target=$target", "commit=$commit", "commit_date=$commitDate", "build_number=$number",
    "rustc=$(& rustc -V)", "msvc=$($env:VCToolsVersion)", "features=default,$features", 'crt=static',
    "needed=$($needed -join ' ')")
foreach ($file in $sourceNames) {
    $info += "source_sha256=$((Get-FileHash -LiteralPath (Join-Path $sources $file)).Hash.ToLower())  $file"
}
($info -join "`n") + "`n" | Set-Content -Encoding ascii -NoNewline "$stage\BUILD-INFO"

# Deterministic zip: sorted entries with the time of the commit.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
function New-Zip([string]$path, [string]$root, [string[]]$files) {
    if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
    $zip = [IO.Compression.ZipFile]::Open($path, 'Create')
    try {
        $ordered = [string[]]$files
        [Array]::Sort($ordered, [StringComparer]::Ordinal)
        foreach ($relative in $ordered) {
            $entry = $zip.CreateEntry($relative.Replace('\', '/'), 'Optimal')
            $entry.LastWriteTime = [DateTimeOffset]::new($commitTime, [TimeSpan]::Zero)
            $to = $entry.Open()
            $from = [IO.File]::OpenRead((Join-Path $root $relative))
            try { $from.CopyTo($to) } finally { $from.Dispose(); $to.Dispose() }
        }
    } finally { $zip.Dispose() }
    $hash = (Get-FileHash -LiteralPath $path).Hash.ToLower()
    "$hash  $(Split-Path -Leaf $path)`n" | Set-Content -Encoding ascii -NoNewline "$path.sha256"
}
$staged = Get-ChildItem -LiteralPath $stage -Recurse -File |
    ForEach-Object { $_.FullName.Substring($stageRoot.Length + 1) }
New-Zip (Join-Path $out "$name.zip") $stageRoot $staged
New-Zip (Join-Path $out "$name-library-sources.zip") $sources $sourceNames

# The installer holds the same files.
& (Join-Path $PSScriptRoot 'build-msi.ps1') (Join-Path $out "$name.zip")

Write-Host "Artifact:        $out\$name.zip"
Write-Host "Library sources: $out\$name-library-sources.zip"
Get-Content "$out\$name.zip.sha256"
