# SPDX-License-Identifier: GPL-3.0-or-later
#
# Checks a Windows Installer package (docs/operations/packaging.md#checks):
#
#     powershell -ExecutionPolicy Bypass -File scripts/test-msi.ps1 <package.msi> -Archive <artifact.zip>
#
# Extracts the package (nothing is installed, no elevation), compares every file with the portable
# archive and reads its shortcuts. With -Install it also installs, runs and removes it: only for a
# disposable system, from an elevated prompt (the CI runner).

param([Parameter(Mandatory = $true)][string]$Package, [Parameter(Mandatory = $true)][string]$Archive, [switch]$Install)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Package = (Resolve-Path -LiteralPath $Package).Path
$Archive = (Resolve-Path -LiteralPath $Archive).Path
function Fail([string]$what) { throw "FAIL: $what" }
function Invoke-Msi([string[]]$options, [string]$log) {
    $process = Start-Process msiexec.exe -ArgumentList ($options + @('/qn', '/norestart', '/l*v', "`"$log`"")) -Wait -PassThru
    if ($process.ExitCode -ne 0) {
        Get-Content -LiteralPath $log -Tail 30 | Write-Host
        Fail "msiexec $($options -join ' ') ended with code $($process.ExitCode)"
    }
}
$expected = ((Get-Content -Raw "$Package.sha256") -split ' ')[0]
if ((Get-FileHash -LiteralPath $Package).Hash -ne $expected) { Fail 'checksum' }

$work = Join-Path ([IO.Path]::GetTempPath()) ("swr-msi-test-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    Expand-Archive -LiteralPath $Archive -DestinationPath "$work\zip"
    $stage = @(Get-ChildItem -LiteralPath "$work\zip" -Directory)[0].FullName
    Invoke-Msi @('/a', "`"$Package`"", "TARGETDIR=`"$work\image`"") "$work\extract.log"
    $program = @(Get-ChildItem -LiteralPath "$work\image" -Recurse -Filter satwebreceiver.exe)
    if ($program.Count -ne 1) { Fail 'the program is not in the package' }
    $installed = $program[0].DirectoryName

    function Get-Tree([string]$root) {
        $tree = @{}
        foreach ($file in Get-ChildItem -LiteralPath $root -Recurse -File) {
            $tree[$file.FullName.Substring($root.Length + 1)] = (Get-FileHash -LiteralPath $file.FullName).Hash
        }
        $tree
    }
    $want = Get-Tree $stage
    $have = Get-Tree $installed
    foreach ($name in $want.Keys) { if ($have[$name] -ne $want[$name]) { Fail "missing or different: $name" } }
    $extra = @($have.Keys | Where-Object { -not $want.ContainsKey($_) } | Sort-Object)
    if (($extra -join '|') -ne 'Open SatWebReceiver.url|start-satwebreceiver.cmd') { Fail "unexpected files: $($extra -join ', ')" }
    Write-Host "contents: $($want.Count) files equal to the archive, plus $($extra -join ' and ')"

    $installer = New-Object -ComObject WindowsInstaller.Installer
    function Invoke-Com($object, [string]$member, [string]$kind, $arguments) { $object.GetType().InvokeMember($member, $kind, $null, $object, $arguments) }
    $database = Invoke-Com $installer 'OpenDatabase' 'InvokeMethod' @($Package, 0)
    function Get-Column([string]$query) {
        $view = Invoke-Com $database 'OpenView' 'InvokeMethod' @($query)
        Invoke-Com $view 'Execute' 'InvokeMethod' $null | Out-Null
        while ($row = Invoke-Com $view 'Fetch' 'InvokeMethod' $null) { Invoke-Com $row 'StringData' 'GetProperty' @(1) }
        Invoke-Com $view 'Close' 'InvokeMethod' $null | Out-Null
    }
    $productName = Get-Column "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='ProductName'"
    $full = (Split-Path -Leaf $stage) -replace '^satwebreceiver-([\d.]+)-.*$', '$1'
    if ($productName -ne "SatWebReceiver $full") { Fail "the name of the package is '$productName'" }
    Write-Host "name: $productName; shortcuts: $((Get-Column 'SELECT `Name` FROM `Shortcut`') -join '; ')"
    $view = $database = $installer = $null
    [GC]::Collect(); [GC]::WaitForPendingFinalizers()

    # The start file finds the program beside it and keeps the data out of the program directory.
    $env:LOCALAPPDATA, $saved = "$work\profile", $env:LOCALAPPDATA
    New-Item -ItemType Directory -Path "$work\profile" | Out-Null
    try { $shown = & "$installed\start-satwebreceiver.cmd" --version } finally { $env:LOCALAPPDATA = $saved }
    if ("$shown" -notmatch [regex]::Escape(" $full ")) { Fail "the start file shows '$shown'" }
    Write-Host "start file: $shown"

    if ($Install) {
        $target = Join-Path $env:ProgramFiles 'SatWebReceiver'
        $menu = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\SatWebReceiver'
        if (Test-Path -LiteralPath $target) { Fail "$target already exists: use a clean system" }
        Invoke-Msi @('/i', "`"$Package`"") "$work\install.log"
        if ("$(& "$target\satwebreceiver.exe" --version)" -notmatch [regex]::Escape(" $full ")) { Fail 'installed version' }
        if (@(Get-ChildItem -LiteralPath $menu -Filter *.lnk).Count -ne 2) { Fail 'start menu' }
        Write-Host "installed: $target"
        Invoke-Msi @('/x', "`"$Package`"") "$work\remove.log"
        foreach ($path in $target, $menu) { if (Test-Path -LiteralPath $path) { Fail "left after the removal: $path" } }
        Write-Host 'removed: nothing left'
    }
    Write-Host "PASS: $(Split-Path -Leaf $Package)"
} finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
