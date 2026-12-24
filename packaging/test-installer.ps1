# Tests the silent update mode of installer.nsi (Setup.exe /S /UPDATE) with Windows PowerShell 5.1.
#
# It builds two stub programs and two Setup exes under a product name, a mutex and registry keys of
# its own, installs them into a new temp folder and removes everything it created.
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$MakeNsis
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Product = 'GitCanvas Installer Test'
$MutexName = 'com.thuantran.gitcanvas.installer-test'
$RegKey = 'Software\GitCanvasInstallerTest'
$UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\GitCanvasInstallerTest'
$StartMenu = Join-Path ([Environment]::GetFolderPath('Programs')) $Product

$Script = Join-Path $PSScriptRoot 'installer.nsi'
$Icon = Join-Path (Split-Path $PSScriptRoot -Parent) 'build\icon.ico'
$Root = Join-Path ([IO.Path]::GetTempPath()) ('gitcanvas-installer-test-' + [guid]::NewGuid().ToString('N'))
$Dir = Join-Path $Root 'install dir'
$Exe = Join-Path $Dir "$Product.exe"
$NewExe = Join-Path $Dir "$Product.new.exe"
$OldExe = Join-Path $Dir "$Product.old.exe"
$StartedFile = Join-Path $Dir 'started.txt'

$script:failed = 0
$script:windowSeen = $false
$script:processes = @()

# A script that writes a registry key by its literal name would write the key of the real app.
$literal = @(Select-String -Path $Script -Pattern '(HKCU|HKLM)\s+"Software')
if ($literal.Count -gt 0) {
    throw "installer.nsi names a registry key that this test cannot redirect: line $($literal[0].LineNumber)"
}

# Everything removed at the end must be something this run created.
foreach ($path in "HKCU:\$RegKey", "HKCU:\$UninstallKey", $StartMenu) {
    if (Test-Path -LiteralPath $path) {
        throw "Left over from an earlier run, remove it by hand first: $path"
    }
}
if (Get-Process -Name $Product -ErrorAction SilentlyContinue) {
    throw "Still running from an earlier run, end it first: $Product"
}

function New-Stub([string]$Version) {
    $path = Join-Path $Root "stub$Version.exe"
    Add-Type -OutputAssembly $path -OutputType WindowsApplication -TypeDefinition @"
using System.IO;
using System.Reflection;
public static class Stub$Version
{
    public static void Main()
    {
        string folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
        File.AppendAllText(Path.Combine(folder, "started.txt"), "$Version");
    }
}
"@
    $path
}

function New-Setup([string]$Version, [string]$Stub) {
    $setup = Join-Path $Root "Setup$Version.exe"
    $log = & $MakeNsis /V2 "/DPRODUCT_NAME=$Product" "/DVERSION=$Version" "/DPORTABLE_SRC=$Stub" `
        "/DOUT_SETUP=$setup" "/DICON_FILE=$Icon" "/DAPP_MUTEX=$MutexName" "/DREG_KEY=$RegKey" `
        "/DUNINSTALL_KEY=$UninstallKey" /DWAIT_STEPS=6 /DSWAP_STEPS=4 $Script
    if ($LASTEXITCODE -ne 0) { throw "makensis failed: $($log -join [Environment]::NewLine)" }
    $setup
}

function Start-Program([string]$Path, [string]$Arguments) {
    $info = New-Object System.Diagnostics.ProcessStartInfo $Path, $Arguments
    $info.UseShellExecute = $false
    $process = [System.Diagnostics.Process]::Start($info)
    $script:processes += $process
    $process
}

# The exit code, or 'timeout'. A silent installer must not show a window, so one is noted.
function Wait-Program($Process) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not $Process.WaitForExit(100)) {
        $Process.Refresh()
        if (-not $Process.HasExited -and $Process.MainWindowHandle -ne [IntPtr]::Zero) {
            $script:windowSeen = $true
        }
        if ($clock.Elapsed.TotalSeconds -gt 30) {
            $Process.Kill()
            [void]$Process.WaitForExit(5000)
            return 'timeout'
        }
    }
    $Process.ExitCode
}

function Invoke-Program([string]$Path, [string]$Arguments) {
    Wait-Program (Start-Program $Path $Arguments)
}

# Polls every 20 ms, for at most 10 seconds.
function Wait-Until([scriptblock]$Condition) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 10) {
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds 20
    }
    $false
}

# Holds a file open while others may only do what $Share allows.
function Lock-File([string]$Path, [string]$Share) {
    [IO.File]::Open($Path, 'Open', 'Read', [IO.FileShare]$Share)
}

# The same for a file the installer is about to write: opened once the installer has closed it.
function Lock-WhenWritten([string]$Path) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 10) {
        try { return Lock-File $Path 'Read' } catch { Start-Sleep -Milliseconds 20 }
    }
    throw "never appeared: $Path"
}

# By name only: none was running before, and the temp folder can have a short and a long spelling.
function Get-StubProcess {
    @(Get-Process -Name $Product -ErrorAction SilentlyContinue)
}

function Get-StartedText {
    try {
        if (Test-Path -LiteralPath $StartedFile) { return [IO.File]::ReadAllText($StartedFile) }
    } catch {
        return '?'
    }
    ''
}

# What the stubs wrote. Waits for $Expected; when nothing should start, gives a stub time to.
function Get-Started([string]$Expected) {
    if ($Expected) {
        [void](Wait-Until { (Get-StartedText) -eq $Expected })
    } else {
        Start-Sleep -Milliseconds 1500
    }
    Get-StartedText
}

function Get-ExeVersion {
    if (-not (Test-Path -LiteralPath $Exe)) { return 'missing' }
    $hash = (Get-FileHash -LiteralPath $Exe).Hash
    if ($hash -eq (Get-FileHash -LiteralPath $Stub1).Hash) { return '1' }
    if ($hash -eq (Get-FileHash -LiteralPath $Stub2).Hash) { return '2' }
    'other'
}

function Get-DisplayVersion {
    try { (Get-ItemProperty -LiteralPath "HKCU:\$UninstallKey").DisplayVersion } catch { 'none' }
}

function Get-Leftovers {
    $found = @()
    if (Test-Path -LiteralPath $NewExe) { $found += 'new' }
    if (Test-Path -LiteralPath $OldExe) { $found += 'old' }
    if ($found.Count -eq 0) { return 'none' }
    $found -join '+'
}

# The state of the installation after a run, as one line to compare.
function Get-State($ExitCode, [string]$ExpectStarted) {
    $started = Get-Started $ExpectStarted
    "exit $ExitCode, exe $(Get-ExeVersion), DisplayVersion $(Get-DisplayVersion), " +
        "started '$started', leftovers $(Get-Leftovers)"
}

# Version 1, freshly installed, with nothing left of the case before.
function Reset-Install {
    Remove-Item -LiteralPath $NewExe, $OldExe, $StartedFile -Force -ErrorAction SilentlyContinue
    $code = Invoke-Program $Setup1 "/S /D=$Dir"
    if ($code -ne 0) { throw "installing version 1 ended with $code" }
}

function Test-Case([string]$Name, [string]$Expected, [scriptblock]$Body) {
    $script:windowSeen = $false
    try {
        $seen = & $Body
    } catch {
        $seen = "error: $($_.Exception.Message)"
    }
    if ($script:windowSeen) { $seen = "$seen, showed a window" }
    if ($seen -eq $Expected) {
        Write-Host "ok   $Name`: $seen"
    } else {
        $script:failed++
        Write-Host "FAIL $Name`: saw $seen; expected $Expected"
    }
    [void](Wait-Until { @(Get-StubProcess).Count -eq 0 })
}

try {
    New-Item -ItemType Directory -Path $Root | Out-Null
    $Stub1 = New-Stub '1'
    $Stub2 = New-Stub '2'
    $Setup1 = New-Setup '1' $Stub1
    $Setup2 = New-Setup '2' $Stub2

    Test-Case 'a plain install starts nothing' `
        "exit 0, exe 1, DisplayVersion 1, started '', leftovers none" {
        $code = Invoke-Program $Setup1 "/S /D=$Dir"
        Get-State $code ''
    }

    Test-Case 'without /UPDATE a running app stops the setup and the uninstaller' `
        "setup 2, uninstaller 2, exe 1, DisplayVersion 1, started '', leftovers none" {
        $uninstaller = Join-Path $Root 'un.exe'
        Copy-Item -LiteralPath (Join-Path $Dir 'Uninstall.exe') -Destination $uninstaller -Force
        $mutex = New-Object System.Threading.Mutex($false, $MutexName)
        try {
            $setup = Invoke-Program $Setup2 '/S'
            $uninstall = Invoke-Program $uninstaller "/S _?=$Dir"
        } finally {
            $mutex.Dispose()
        }
        $state = (Get-State 0 '') -replace '^exit 0, ', ''
        "setup $setup, uninstaller $uninstall, $state"
    }

    Test-Case 'an update replaces the exe in the same folder and starts it' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        $code = Invoke-Program $Setup2 '/S /UPDATE'
        Get-State $code '2'
    }

    Test-Case '/UPDATE is silent without /S' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        Reset-Install
        $code = Invoke-Program $Setup2 '/UPDATE'
        Get-State $code '2'
    }

    Test-Case 'the update waits for the app to close' `
        "waited True, exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        Reset-Install
        $mutex = New-Object System.Threading.Mutex($false, $MutexName)
        try {
            $setup = Start-Program $Setup2 '/S /UPDATE'
            Start-Sleep -Milliseconds 1500
            $waited = -not $setup.HasExited
        } finally {
            $mutex.Dispose()
        }
        $code = Wait-Program $setup
        "waited $waited, $(Get-State $code '2')"
    }

    Test-Case 'the app never closes: nothing changes and nothing starts' `
        "exit 3, exe 1, DisplayVersion 1, started '', leftovers none" {
        Reset-Install
        $mutex = New-Object System.Threading.Mutex($false, $MutexName)
        try {
            $code = Invoke-Program $Setup2 '/S /UPDATE'
            Get-State $code ''
        } finally {
            $mutex.Dispose()
        }
    }

    # Not FileShare.None: that also forbids running the exe, so version 1 could not be started.
    Test-Case 'the exe cannot be replaced: the old version stays and starts' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers none" {
        Reset-Install
        $lock = Lock-File $Exe 'Read'
        try {
            $code = Invoke-Program $Setup2 '/S /UPDATE'
            $started = Get-Started '1'
        } finally {
            $lock.Dispose()
        }
        Get-State $code $started
    }

    Test-Case 'the new exe cannot be written: the exe is left alone' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers none" {
        Reset-Install
        # Writing is refused, renaming and deleting are not: an ignored write error would
        # move this file into the place of the exe.
        [IO.File]::WriteAllText($NewExe, 'not a program')
        $lock = Lock-File $NewExe 'Read, Delete'
        try {
            $code = Invoke-Program $Setup2 '/S /UPDATE'
            $started = Get-Started '1'
        } finally {
            $lock.Dispose()
        }
        Get-State $code $started
    }

    # The exe is locked until the new one is written, so that the new one can be locked in time.
    Test-Case 'the new exe cannot take its place: the old one is renamed back' `
        "renamed away True, exit 4, exe 1, DisplayVersion 1, started '1', leftovers new" {
        Reset-Install
        $locks = @(Lock-File $Exe 'Read')
        try {
            $setup = Start-Program $Setup2 '/S /UPDATE'
            $locks += Lock-WhenWritten $NewExe
            $locks[0].Dispose()
            $renamed = Wait-Until { Test-Path -LiteralPath $OldExe }
            $code = Wait-Program $setup
            "renamed away $renamed, $(Get-State $code '1')"
        } finally {
            foreach ($lock in $locks) { $lock.Dispose() }
        }
    }

    Test-Case 'the old exe cannot be renamed back either: it is copied back' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers new+old" {
        Reset-Install
        $locks = @(Lock-File $Exe 'Read')
        try {
            $setup = Start-Program $Setup2 '/S /UPDATE'
            $locks += Lock-WhenWritten $NewExe
            $locks[0].Dispose()
            $locks += Lock-WhenWritten $OldExe
            $code = Wait-Program $setup
            Get-State $code '1'
        } finally {
            foreach ($lock in $locks) { $lock.Dispose() }
        }
    }

    Test-Case 'the app is opened between two tries: nothing changes' `
        "exit 3, exe 1, DisplayVersion 1, started '', leftovers none" {
        Reset-Install
        $lock = Lock-File $Exe 'Read'
        $mutex = $null
        try {
            $setup = Start-Program $Setup2 '/S /UPDATE'
            if (-not (Wait-Until { Test-Path -LiteralPath $NewExe })) { throw 'no new exe' }
            $mutex = New-Object System.Threading.Mutex($false, $MutexName)
            Start-Sleep -Milliseconds 100
            $lock.Dispose()
            $code = Wait-Program $setup
            Get-State $code ''
        } finally {
            $lock.Dispose()
            if ($mutex) { $mutex.Dispose() }
        }
    }

    Test-Case 'the app is opened after the old exe is gone: no second copy starts' `
        "exit 4, exe 1, DisplayVersion 1, started '', leftovers new" {
        Reset-Install
        $locks = @(Lock-File $Exe 'Read')
        $mutex = $null
        try {
            $setup = Start-Program $Setup2 '/S /UPDATE'
            $locks += Lock-WhenWritten $NewExe
            $locks[0].Dispose()
            if (-not (Wait-Until { Test-Path -LiteralPath $OldExe })) { throw 'no old exe' }
            $mutex = New-Object System.Threading.Mutex($false, $MutexName)
            $code = Wait-Program $setup
            Get-State $code ''
        } finally {
            foreach ($lock in $locks) { $lock.Dispose() }
            if ($mutex) { $mutex.Dispose() }
        }
    }

    Test-Case 'uninstall also removes left-over exes' `
        'exit 0, folder False, registry False False, start menu False' {
        Reset-Install
        Copy-Item -LiteralPath $Stub1 -Destination $OldExe
        Copy-Item -LiteralPath $Stub1 -Destination $NewExe
        # Run a copy with _?= so that the uninstaller itself is waited for.
        $uninstaller = Join-Path $Root 'un.exe'
        Copy-Item -LiteralPath (Join-Path $Dir 'Uninstall.exe') -Destination $uninstaller
        $code = Invoke-Program $uninstaller "/S _?=$Dir"
        "exit $code, folder $(Test-Path -LiteralPath $Dir), " +
            "registry $(Test-Path "HKCU:\$RegKey") $(Test-Path "HKCU:\$UninstallKey"), " +
            "start menu $(Test-Path -LiteralPath $StartMenu)"
    }
} catch {
    $script:failed++
    Write-Host "FAIL the test could not run: $($_.Exception.Message)"
} finally {
    foreach ($process in $script:processes) {
        if (-not $process.HasExited) {
            $process.Kill()
            [void]$process.WaitForExit(5000)
        }
    }
    [void](Wait-Until { @(Get-StubProcess).Count -eq 0 })
    Get-StubProcess | Stop-Process -Force -ErrorAction SilentlyContinue
    foreach ($path in "HKCU:\$RegKey", "HKCU:\$UninstallKey", $StartMenu, $Root) {
        if (Test-Path -LiteralPath $path) {
            Remove-Item -LiteralPath $path -Recurse -Force -ErrorAction Continue
        }
    }
}

if ($script:failed -gt 0) {
    Write-Host "$($script:failed) failed"
    exit 1
}
exit 0
