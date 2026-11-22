# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
Builds and runs SatWebReceiver on Windows x86_64.

.DESCRIPTION
Checks the development dependencies, offers to install the missing required ones (always asking
first), builds and runs the application. `build -Target linux-arm64` (or linux-x64) cross-compiles
through WSL by running run.sh inside the Linux distribution on this same checkout.
Documentation: docs/development/setup.md.

.PARAMETER Command
run (default), build, test, check, clean, version or help.

.PARAMETER Release
Use the release profile.

.PARAMETER Target
linux-x64 or linux-arm64: build for Linux through WSL (build and check only).

.PARAMETER Features
Cargo features, comma separated (for example driver-airspy). When omitted, a native build includes
the SDR drivers (driver-airspy, driver-rtlsdr) whose library is installed; -Features '' includes none.

.PARAMETER AppArgs
Arguments passed to the application by the run command.

.EXAMPLE
.\run.ps1 check

.EXAMPLE
.\run.ps1 build -Release -Target linux-arm64
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [string]$Command = 'run',
    [switch]$Release,
    [ValidateSet('', 'linux-x64', 'linux-arm64')]
    [string]$Target = '',
    [string]$Features = '',
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$AppArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$Root = $PSScriptRoot
Set-Location -LiteralPath $Root

# --- Dependency list (single place; versions come from docs/development/dependencies.md) ---------
$NodeMin = [version]'24.15'
$RustMinMatch = Select-String -Path (Join-Path $Root 'Cargo.toml') -Pattern '^rust-version\s*=\s*"([0-9.]+)"' |
    Select-Object -First 1
$RustMin = if ($RustMinMatch) { [version]$RustMinMatch.Matches[0].Groups[1].Value } else { [version]'1.95' }
# winget package identifiers: id, label, extra arguments, needs administrator rights.
$WingetPackages = @{
    git   = @{ Id = 'Git.Git'; Label = 'Git'; Extra = @(); Admin = $false }
    rust  = @{ Id = 'Rustlang.Rustup'; Label = 'Rust toolchain (rustup)'; Extra = @(); Admin = $false }
    msvc  = @{
        Id = 'Microsoft.VisualStudio.2022.BuildTools'
        Label = 'Visual Studio 2022 Build Tools with the C++ workload'
        Extra = @('--override', '--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended')
        Admin = $true
    }
    node  = @{ Id = 'OpenJS.NodeJS.LTS'; Label = 'Node.js LTS'; Extra = @(); Admin = $false }
}
# Native SDR libraries of the driver features (docs/modules/swr-sdr-hal.md#linking-policy): the
# official Windows build, checked by SHA-256 and unpacked under $NativeRoot (no administrator
# rights). Each driver task that links a library adds its entry.
$NativeRoot = Join-Path $env:LOCALAPPDATA 'SatWebReceiver\native'
$NativeLibraries = [ordered]@{
    'driver-airspy' = @{
        Name     = 'airspy'
        Label    = 'libairspy 1.0.10 (official Windows build, github.com/airspy/airspyone_host release v1.0.10)'
        Url      = 'https://github.com/airspy/airspyone_host/releases/download/v1.0.10/airspy_host_tools_win32_x86_x64_v1_0_10.zip'
        Sha256   = 'FCF1F0E10A8377A342162D0E7E929C1221B013573F80205544D681E1F9D4A551'
        Folder   = 'airspy_host_tools_win32_x86_x64_v1_0_10/x64'
        Files    = @('airspy.lib', 'airspy.dll')
        Variable = 'SWR_AIRSPY_LIB_DIR'
    }
    'driver-rtlsdr' = @{
        Name     = 'rtlsdr'
        Label    = 'librtlsdr V1.4.0 (RTL-SDR Blog Windows build, github.com/rtlsdrblog/rtl-sdr-blog release V1.4.0)'
        Url      = 'https://github.com/rtlsdrblog/rtl-sdr-blog/releases/download/V1.4.0/Release.zip'
        Sha256   = '7EF33F1304647F65E5E0FDE43637A73D54F076E91E651A3CECC4F55A17FD9815'
        Folder   = 'x64'
        Files    = @('rtlsdr.lib', 'rtlsdr.dll')
        Variable = 'SWR_RTLSDR_LIB_DIR'
    }
}
# -------------------------------------------------------------------------------------------------

$BinName = 'satwebreceiver.exe'
$script:MissingRequired = [System.Collections.Generic.List[string]]::new()
$script:ToInstall = [System.Collections.Generic.List[string]]::new()
$script:NativeToInstall = [System.Collections.Generic.List[string]]::new()

function Write-Info {
    param([string]$Message)
    Write-Output $Message
}

function Stop-WithError {
    param([string]$Message)
    [Console]::Error.WriteLine("error: $Message")
    exit 1
}

function Test-Interactive {
    return ([Environment]::UserInteractive -and -not [Console]::IsInputRedirected -and -not [Console]::IsOutputRedirected)
}

function Get-FirstVersion {
    param([string]$Text)
    $match = [regex]::Match($Text, '\d+(\.\d+){1,3}')
    if ($match.Success) { return [version]$match.Value }
    return $null
}

function Test-FrontendPresent {
    return (Test-Path -LiteralPath (Join-Path $Root 'frontend/package.json'))
}

function Write-Found {
    param([string]$Message)
    Write-Output "  [ok]       $Message"
}

function Add-Missing {
    param([string]$Message, [string]$Package = '', [switch]$Optional)
    if ($Optional) {
        Write-Output "  [optional] $Message"
        return
    }
    Write-Output "  [MISSING]  $Message"
    $script:MissingRequired.Add($Message)
    if ($Package -and -not $script:ToInstall.Contains($Package)) { $script:ToInstall.Add($Package) }
}

function Get-VisualStudioCpp {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path -LiteralPath $vswhere)) { return $null }
    $found = & $vswhere -latest -products '*' -requires 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' -property installationVersion
    if ($found) { return ($found | Select-Object -First 1) }
    return $null
}

function Get-WslDistributions {
    if (-not (Get-Command wsl.exe -ErrorAction SilentlyContinue)) { return @() }
    $raw = & wsl.exe --list --quiet 2>$null
    if ($LASTEXITCODE -ne 0 -or -not $raw) { return @() }
    # wsl.exe writes UTF-16: remove the NUL characters when it was decoded as single bytes.
    return @($raw | ForEach-Object { ($_ -replace "`0", '').Trim() } | Where-Object { $_ })
}

# The hardware drivers a native build includes by default when their library is installed.
$DefaultDrivers = @('driver-airspy', 'driver-rtlsdr')
$FeaturesGiven = $PSBoundParameters.ContainsKey('Features')

# Without -Features, a native build includes each default driver whose native library is installed,
# so a receiver plugged into the computer is detected (task 230); a missing library is offered for
# installation (explicit yes), and a declined one leaves its driver out. -Features (even '') keeps the
# choice explicit.
function Select-DefaultDrivers {
    if ($FeaturesGiven -or $Target) { return }
    $included = @()
    foreach ($feature in $DefaultDrivers) {
        $library = $NativeLibraries[$feature]
        $directory = Get-NativeLibraryDirectory $library
        $present = @($library.Files | Where-Object { -not (Test-Path -LiteralPath (Join-Path $directory $_)) }).Count -eq 0
        if ($present) {
            $included += $feature
        } elseif (Test-Interactive) {
            Write-Info "SDR driver $feature needs $($library.Name), not installed in $directory"
            if (Install-NativeLibrary $feature -Optional) { $included += $feature }
        } else {
            Write-Info "SDR driver $feature not included: $($library.Name) is not installed in $directory (no terminal to offer it)"
        }
    }
    $script:Features = $included -join ','
    if ($included.Count -gt 0) {
        Write-Info "SDR drivers included: $($script:Features) (their libraries are installed; -Features '' builds without them)"
    } else {
        Write-Info 'No SDR driver included: no driver library is installed'
    }
}

function Get-FeatureList {
    return @($Features -split ',' | ForEach-Object { $_.Trim() } | Where-Object { $_ })
}

function Get-NativeLibraryDirectory {
    param([hashtable]$Library)
    $configured = [Environment]::GetEnvironmentVariable($Library.Variable)
    if ($configured) { return $configured }
    return (Join-Path $NativeRoot $Library.Name)
}

function Test-NativeLibrary {
    foreach ($feature in Get-FeatureList) {
        if (-not $NativeLibraries.Contains($feature)) { continue }
        $library = $NativeLibraries[$feature]
        $directory = Get-NativeLibraryDirectory $library
        $present = @($library.Files | Where-Object { -not (Test-Path -LiteralPath (Join-Path $directory $_)) }).Count -eq 0
        if ($present) {
            Write-Found "$($library.Name) in $directory (feature $feature)"
        } else {
            Add-Missing "$($library.Name) library (feature $feature; expected in $directory)"
            if (-not $script:NativeToInstall.Contains($feature)) { $script:NativeToInstall.Add($feature) }
        }
    }
}

# Downloads and unpacks the library of $Feature after an explicit yes. Declined: the script stops, or,
# with -Optional (a default driver, task 230), returns $false and the build goes on without it.
function Install-NativeLibrary {
    param([string]$Feature, [switch]$Optional)
    $library = $NativeLibraries[$Feature]
    $directory = Get-NativeLibraryDirectory $library
    Write-Info ''
    Write-Info "Install $($library.Label):"
    Write-Info "  download  $($library.Url)"
    Write-Info "  SHA-256   $($library.Sha256)"
    Write-Info "  into      $directory (no administrator rights)"
    if (-not (Request-Confirmation 'Download and install it?')) {
        if ($Optional) {
            Write-Info "  $($library.Name) not installed: the build goes on without $Feature"
            return $false
        }
        Stop-WithError "$($library.Name) was not installed"
    }
    $work = Join-Path ([IO.Path]::GetTempPath()) ("swr-native-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        $archive = Join-Path $work 'library.zip'
        Invoke-WebRequest -Uri $library.Url -OutFile $archive -UseBasicParsing
        $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash
        if ($hash -ne $library.Sha256) {
            Stop-WithError "$($library.Name): the download does not match the expected SHA-256 ($hash); nothing was installed"
        }
        $unpacked = Join-Path $work 'unpacked'
        Expand-Archive -LiteralPath $archive -DestinationPath $unpacked
        $source = Join-Path $unpacked $library.Folder
        New-Item -ItemType Directory -Force -Path $directory | Out-Null
        Get-ChildItem -LiteralPath $source -File | Copy-Item -Destination $directory -Force
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Info "  installed in $directory"
    return $true
}

# Makes the native libraries of the enabled features visible to the build (link search path) and
# to the processes it starts (DLL search path), for this session only.
function Enable-NativeLibraryPath {
    foreach ($feature in Get-FeatureList) {
        if (-not $NativeLibraries.Contains($feature)) { continue }
        $library = $NativeLibraries[$feature]
        $directory = Get-NativeLibraryDirectory $library
        [Environment]::SetEnvironmentVariable($library.Variable, $directory)
        if (($env:Path -split ';') -notcontains $directory) { $env:Path = "$directory;$env:Path" }
    }
}

function Test-Dependencies {
    $script:MissingRequired.Clear()
    $script:ToInstall.Clear()
    $script:NativeToInstall.Clear()
    Write-Info "Dependency check (Windows x86_64)"

    if ([Environment]::Is64BitOperatingSystem -eq $false) {
        Stop-WithError '32-bit Windows is not supported'
    }

    if (Get-Command git -ErrorAction SilentlyContinue) {
        Write-Found ((& git --version) -join ' ')
    } else {
        Add-Missing 'git (source revision in the version string)' 'git' -Optional
    }

    if ((Get-Command rustc -ErrorAction SilentlyContinue) -and (Get-Command cargo -ErrorAction SilentlyContinue)) {
        $rustVersion = Get-FirstVersion ((& rustc --version) -join ' ')
        if ($rustVersion -ge $RustMin) {
            Write-Found "rust $rustVersion (>= $RustMin)"
        } else {
            Add-Missing "rust $rustVersion is older than $RustMin (run: rustup update)"
        }
    } else {
        Add-Missing 'rust toolchain (rustup, rustc, cargo)' 'rust'
    }

    $vs = Get-VisualStudioCpp
    if ($vs) {
        Write-Found "Visual Studio C++ build tools $vs"
    } else {
        Add-Missing 'Visual Studio 2022 Build Tools with the C++ workload (required by the bundled SQLite)' 'msvc'
    }

    $nodeRequired = Test-FrontendPresent
    if ((Get-Command node -ErrorAction SilentlyContinue) -and (Get-Command npm -ErrorAction SilentlyContinue)) {
        $nodeVersion = Get-FirstVersion ((& node --version) -join ' ')
        if ($nodeVersion -ge $NodeMin) {
            Write-Found "node $nodeVersion, npm $((& npm --version) -join ' ') (>= $NodeMin)"
        } elseif ($nodeRequired) {
            Add-Missing "node $nodeVersion is older than $NodeMin (install Node.js 24 LTS)" 'node'
        } else {
            Add-Missing "node $nodeVersion is older than $NodeMin (needed once the frontend exists)" -Optional
        }
    } elseif ($nodeRequired) {
        Add-Missing "node >= $NodeMin and npm (frontend build)" 'node'
    } else {
        Add-Missing "node >= $NodeMin and npm (needed once the frontend exists)" -Optional
    }

    Test-NativeLibrary

    if ($Target) { Test-WslToolchain }
}

function Test-WslToolchain {
    $distros = Get-WslDistributions
    if ($distros.Count -eq 0) {
        Add-Missing 'WSL with a Linux distribution (install: wsl --install -d Ubuntu; needs administrator rights and a restart)'
        return
    }
    Write-Found "WSL distribution $($distros[0])"
    Write-Output "  [note]     the Linux-side tools (Rust target, cross linker, sysroot) are checked by run.sh inside WSL"
}

function Request-Confirmation {
    param([string]$Question)
    $answer = Read-Host "$Question [y/N]"
    return ($answer -match '^(y|yes)$')
}

function Install-Missing {
    if ($script:MissingRequired.Count -eq 0) { return }
    Write-Info ''
    Write-Info 'Missing required items:'
    $script:MissingRequired | ForEach-Object { Write-Output "  - $_" }
    if ($script:ToInstall.Count -eq 0 -and $script:NativeToInstall.Count -eq 0) {
        Stop-WithError 'install the items above and run again'
    }
    if (-not (Test-Interactive)) {
        Stop-WithError 'no terminal: nothing was installed. Install the items above and run again'
    }
    if ($script:ToInstall.Count -gt 0 -and -not (Get-Command winget -ErrorAction SilentlyContinue)) {
        Stop-WithError 'winget is not available: install the items above manually and run again'
    }
    foreach ($feature in @($script:NativeToInstall)) { [void](Install-NativeLibrary $feature) }
    foreach ($key in $script:ToInstall) {
        $package = $WingetPackages[$key]
        $arguments = @('install', '--id', $package.Id, '--exact', '--source', 'winget') + $package.Extra
        Write-Info ''
        Write-Info "Install $($package.Label):"
        Write-Info "  winget $($arguments -join ' ')"
        if ($package.Admin) { Write-Info '  (this installer asks for administrator rights)' }
        if (-not (Request-Confirmation 'Run this command?')) {
            Stop-WithError "$($package.Label) was not installed"
        }
        & winget @arguments
        if ($LASTEXITCODE -ne 0) { Stop-WithError "winget failed for $($package.Id) (exit code $LASTEXITCODE)" }
    }
    # Refresh the path of this session so the new tools are found without restarting the terminal.
    $machine = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $user = [Environment]::GetEnvironmentVariable('Path', 'User')
    $env:Path = "$machine;$user"
    Write-Info ''
    Write-Info 'Checking again after the installation'
    Test-Dependencies
    if ($script:MissingRequired.Count -gt 0) {
        Stop-WithError 'required items are still missing (a new terminal may be needed)'
    }
}

function Confirm-Dependencies {
    Test-Dependencies
    Install-Missing
    Enable-NativeLibraryPath
}

function Get-CargoArguments {
    $cargoArguments = @('--locked')
    if ($Release) { $cargoArguments += '--release' }
    if ($Features) { $cargoArguments += @('--features', $Features) }
    return $cargoArguments
}

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { Stop-WithError "$Program failed (exit code $LASTEXITCODE)" }
}

function Build-Frontend {
    if (-not (Test-FrontendPresent)) { return }
    $dist = Join-Path $Root 'frontend/dist'
    $stamp = Join-Path $dist '.build-stamp'
    if (Test-Path -LiteralPath $stamp) {
        $stampTime = (Get-Item -LiteralPath $stamp).LastWriteTimeUtc
        $newer = Get-ChildItem -LiteralPath (Join-Path $Root 'frontend') -Recurse -File -Force |
            Where-Object { $_.FullName -notmatch '[\\/](node_modules|dist)[\\/]' -and $_.LastWriteTimeUtc -gt $stampTime } |
            Select-Object -First 1
        if (-not $newer) {
            Write-Info 'Frontend is up to date'
            return
        }
    }
    Write-Info 'Building the frontend'
    Push-Location -LiteralPath (Join-Path $Root 'frontend')
    try {
        Invoke-Checked 'npm' @('ci')
        Invoke-Checked 'npm' @('run', 'build')
    } finally {
        Pop-Location
    }
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    New-Item -ItemType File -Force -Path $stamp | Out-Null
}

function Get-BinaryPath {
    $profileName = if ($Release) { 'release' } else { 'debug' }
    return (Join-Path $Root "target/$profileName/$BinName")
}

function Build-Native {
    Build-Frontend
    Write-Info 'Building the backend'
    Invoke-Checked 'cargo' (@('build', '--workspace') + (Get-CargoArguments))
}

function Build-ThroughWsl {
    $distros = Get-WslDistributions
    if ($distros.Count -eq 0) {
        Stop-WithError 'WSL has no Linux distribution: run "wsl --install -d Ubuntu" and try again'
    }
    $distro = $distros[0]
    Write-Info "Cross-compiling $Target inside WSL ($distro)"
    $linuxArguments = @('./run.sh', 'build', '--target', $Target)
    if ($Release) { $linuxArguments += '--release' }
    if ($Features) { $linuxArguments += @('--features', $Features) }
    & wsl.exe -d $distro --cd $Root -- bash @linuxArguments
    if ($LASTEXITCODE -ne 0) {
        Stop-WithError "the build inside WSL failed or items are missing (exit code $LASTEXITCODE); see the list above"
    }
    Write-Info "Artifact: dist/$Target/satwebreceiver"
}

function Show-Version {
    $binary = Get-BinaryPath
    if (-not (Test-Path -LiteralPath $binary)) { Stop-WithError 'the application is not built yet (run .\run.ps1 build)' }
    & $binary --version
}

function Invoke-Tests {
    Invoke-Checked 'cargo' @('fmt', '--all', '--check')
    Invoke-Checked 'cargo' @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
    Invoke-Checked 'cargo' @('test', '--workspace', '--locked')
    if (Test-FrontendPresent) {
        Push-Location -LiteralPath (Join-Path $Root 'frontend')
        try {
            Invoke-Checked 'npm' @('ci')
            Invoke-Checked 'npm' @('run', 'lint')
            Invoke-Checked 'npm' @('run', 'typecheck')
            Invoke-Checked 'npm' @('test')
        } finally {
            Pop-Location
        }
    }
}

function Clear-Build {
    Invoke-Checked 'cargo' @('clean')
    foreach ($path in @('frontend/dist', 'dist')) {
        $full = Join-Path $Root $path
        if (Test-Path -LiteralPath $full) { Remove-Item -LiteralPath $full -Recurse -Force }
    }
    Write-Info 'Cleaned (the local build counter .build/ was kept)'
}

if ($Target -and $Command -ne 'build' -and $Command -ne 'check') {
    Stop-WithError '-Target applies to the build and check commands only'
}

function Show-Help {
    @'
Usage: .\run.ps1 [command] [-Release] [-Target <linux-x64|linux-arm64>] [-Features <list>] [app arguments]
       .\run.ps1 --help

Commands:
  run        Build if needed, then start the application (default)
  build      Build the backend and the frontend
  test       Run the same checks as CI: format, lint and tests
  check      Check the dependencies only; installs nothing
  clean      Remove build output (the local build counter .build/ is kept)
  version    Print the version of the built application
  help       Print this help (also --help, -h)

Build options:
  -Release                  Release profile (required for live reception)
  -Target <linux-x64|linux-arm64>
                            Cross-build for Linux through WSL (build and check only)
  -Features <list>          Cargo features, comma separated, e.g. -Features driver-airspy,driver-rtlsdr
                            Without it, a native build adds the hardware drivers whose library is
                            installed (driver-airspy, driver-rtlsdr); -Features '' adds none.
                            Features given replace the default driver choice, not the crate defaults.

Cargo features (crate app):
  Always on by default (no native library):
    driver-simulated   Simulated SDR for tests and demonstration
    driver-file        IQ file source (SigMF and raw IQ playback)
    driver-rtltcp      rtl_tcp client: RTL-SDR served over the network
    driver-spyserver   SpyServer client: Airspy SpyServer receivers over the network
  Hardware drivers (need the native library; run.ps1 can download the first two):
    driver-rtlsdr      RTL-SDR (librtlsdr, RTL-SDR Blog build)
    driver-airspy      Airspy and Airspy Mini (libairspy)
    driver-soapysdr    Additional devices through SoapySDR

Remote receivers need no feature beyond the defaults: add them in the web interface under
Configuration > SDR > Remote SDR sources.

Application arguments: everything else is passed to the application by the run command.
Documentation: docs/development/setup.md
'@ | Write-Output
}

if ($Command -in @('--help', '-h', '-?', '/?') -or
    ($AppArgs.Count -gt 0 -and $AppArgs[0] -in @('--help', '-h', '-?', '/?'))) {
    Show-Help
    exit 0
}
if ($Command -notin @('run', 'build', 'test', 'check', 'clean', 'version', 'help')) {
    Stop-WithError "unknown command '$Command' (try .\run.ps1 --help)"
}

switch ($Command) {
    'help' {
        Show-Help
    }
    'check' {
        Test-Dependencies
        if ($script:MissingRequired.Count -gt 0) {
            Write-Info ''
            Write-Info "Missing required items: $($script:MissingRequired.Count). Nothing was installed."
            exit 1
        }
    }
    'version' { Show-Version }
    'clean' { Clear-Build }
    'test' {
        Select-DefaultDrivers
        Confirm-Dependencies
        Invoke-Tests
    }
    'build' {
        Select-DefaultDrivers
        Confirm-Dependencies
        if ($Target) {
            Build-ThroughWsl
        } else {
            Build-Native
            Show-Version
        }
    }
    'run' {
        Select-DefaultDrivers
        Confirm-Dependencies
        Build-Native
        Show-Version
        # The dev profile is unoptimized: its demodulator cannot keep up with a live receiver.
        if (-not $Release) {
            Write-Info 'Note: development build; live reception can lose samples. Use -Release to receive.'
        }
        & (Get-BinaryPath) @AppArgs
        exit $LASTEXITCODE
    }
}
