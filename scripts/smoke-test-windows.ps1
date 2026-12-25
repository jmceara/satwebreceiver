# SPDX-License-Identifier: GPL-3.0-or-later
#
# Smoke test of a Windows release artifact (docs/development/release-artifacts.md#windows-x86_64):
#
#     powershell -ExecutionPolicy Bypass -File scripts/smoke-test-windows.ps1 <artifact.zip>
#
# It extracts the archive into a temporary directory, starts the program on the loopback port
# SWR_SMOKE_PORT (default 18791) with a temporary data directory and a PATH that holds only Windows,
# checks the libraries, the version, the interface and the API, records from the simulated receiver,
# then stops the program it started and removes everything.

param([Parameter(Mandatory = $true)][string]$Artifact)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Artifact = (Resolve-Path -LiteralPath $Artifact).Path
$port = if ($env:SWR_SMOKE_PORT) { [int]$env:SWR_SMOKE_PORT } else { 18791 }
$base = "http://127.0.0.1:$port"

function Assert-That([bool]$condition, [string]$message) {
    if (-not $condition) { throw "FAIL: $message" }
}

$expected = (Get-Content -LiteralPath "$Artifact.sha256" -Raw).Split(' ')[0]
Assert-That ((Get-FileHash -LiteralPath $Artifact).Hash -eq $expected) 'checksum mismatch'
Write-Host 'checksum: ok'

$work = Join-Path ([IO.Path]::GetTempPath()) "swr-smoke-$PID"
New-Item -ItemType Directory -Force -Path "$work\data" | Out-Null
$process = $null
$oldPath = $env:PATH
try {
    Expand-Archive -LiteralPath $Artifact -DestinationPath $work
    $dir = (Get-ChildItem -LiteralPath $work -Directory -Filter 'satwebreceiver-*').FullName
    $exe = Join-Path $dir 'satwebreceiver.exe'
    Write-Host "system: $((Get-CimInstance Win32_OperatingSystem).Caption)"

    # Nothing of the build machine may stand in for a bundled library.
    $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
    $version = & $exe --version
    Assert-That ($LASTEXITCODE -eq 0) '--version'
    Write-Host "version: $version"
    $number = [regex]::Match((Get-Content -LiteralPath "$dir\BUILD-INFO" -Raw), '(?m)^build_number=(\d+)').Groups[1].Value
    Assert-That ("$version".Contains(".$number (")) "version does not show build number $number"
    $fileVersion = (Get-Item -LiteralPath $exe).VersionInfo.FileVersionRaw
    Assert-That ($fileVersion.Revision -eq [int]$number) "file version $fileVersion does not end in $number"
    Write-Host "file version: $fileVersion"

    '{"schemaVersion":1,"sdr":{"simulatedDevicesEnabled":true}}' |
        Set-Content -Encoding ascii "$work\data\satwebreceiver.json"
    $env:SATWEBRECEIVER_NETWORK_PORT = "$port"
    $env:SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS = '127.0.0.1'
    $process = Start-Process -FilePath $exe -ArgumentList '--data-dir', "`"$work\data`"" -PassThru -NoNewWindow `
        -RedirectStandardOutput "$work\run.log" -RedirectStandardError "$work\error.log"
    $page = $null
    foreach ($try in 1..60) {
        Assert-That (-not $process.HasExited) 'the program stopped while starting'
        try { $page = Invoke-WebRequest -Uri "$base/" -UseBasicParsing -TimeoutSec 5; break } catch { Start-Sleep -Milliseconds 500 }
    }
    Assert-That ($null -ne $page -and $page.StatusCode -eq 200) 'the interface is not served'
    $asset = [regex]::Match($page.Content, '/assets/index-[A-Za-z0-9_-]*\.js').Value
    Assert-That ($asset -ne '') 'no script in the page'
    Assert-That ((Invoke-WebRequest -Uri "$base$asset" -UseBasicParsing).StatusCode -eq 200) "the script $asset is not served"
    Write-Host "interface: served ($asset)"

    foreach ($dll in 'libusb-1.0.dll', 'pthreadVC3.dll', 'airspy.dll', 'rtlsdr.dll') {
        $module = (Get-Process -Id $process.Id).Modules | Where-Object { $_.ModuleName -eq $dll }
        Assert-That ($null -ne $module -and $module.FileName.StartsWith($dir, 'OrdinalIgnoreCase')) `
            "$dll is not loaded from the program directory"
    }
    Write-Host 'bundled libraries: loaded from the program directory'

    function Invoke-Api([string]$method, [string]$path, [string]$body) {
        $options = @{ Method = $method; Uri = "$base$path"; Headers = @{ Origin = $base }; UseBasicParsing = $true }
        if ($body) { $options.Body = $body; $options.ContentType = 'application/json' }
        Invoke-RestMethod @options
    }
    $info = Invoke-WebRequest -Uri "$base/api/v1/system/info" -UseBasicParsing
    Assert-That ($info.Content -match "`"number`":$number[,}]") "the API does not report build $number"

    $id = $null
    foreach ($try in 1..30) {
        $devices = Invoke-Api GET '/api/v1/sdr/devices'
        $id = ($devices.devices | Where-Object { $_.driver -eq 'simulated' } | Select-Object -First 1).id
        if ($id) { break }
        Start-Sleep -Seconds 1
    }
    foreach ($driver in $devices.drivers | Where-Object { $_.id -in 'airspy', 'rtlsdr' }) {
        Assert-That ($driver.state -eq 'Available') "driver $($driver.id) is $($driver.state)"
    }
    Assert-That ([bool]$id) 'no simulated device'
    $encoded = [Uri]::EscapeDataString($id)
    Invoke-Api POST "/api/v1/sdr/devices/$encoded/connect" | Out-Null
    Invoke-Api PUT "/api/v1/sdr/devices/$encoded/settings" '{"frequencyHz":137500000,"sampleRateSps":2400000,"gain":{"overallDb":10}}' | Out-Null
    Invoke-Api POST '/api/v1/recordings' "{`"device`":`"$id`",`"maxDurationSeconds`":5}" | Out-Null
    Start-Sleep -Seconds 2
    $status = Invoke-Api GET "/api/v1/sdr/devices/$encoded/status"
    Assert-That ($status.state.lifecycle -eq 'streaming') "the simulated device is $($status.state.lifecycle)"
    Assert-That ($status.stream.blocks -gt 0) 'no samples were read'
    Write-Host 'stream: running, samples read'
    Start-Sleep -Seconds 5
    Invoke-Api POST "/api/v1/sdr/devices/$encoded/disconnect" | Out-Null
    Assert-That (-not $process.HasExited) 'the program stopped during the test'
    Write-Host "PASS: $(Split-Path -Leaf $Artifact)"
} finally {
    $env:PATH = $oldPath
    # A console program started here has no window to close: it is ended.
    if ($process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
