# Tests the silent update mode of installer.nsi (Setup.exe /S /NCRC /UPDATE) with Windows PowerShell
# 5.1.
#
# It builds stub programs and Setup exes under a product name, mutexes and registry keys of its own,
# installs them into a new temp folder and removes everything it created.
#
# No case depends on acting within a few seconds: a file or mutex is held before the installer
# starts, or the Setup of that case tries for half a minute.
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
# The installers get a temp folder inside: a killed one leaves its plugin folder behind.
$SetupTemp = Join-Path $Root 'temp'
$Dir = Join-Path $Root 'install dir'
$Exe = Join-Path $Dir "$Product.exe"
$NewExe = Join-Path $Dir "$Product.new.exe"
$OldExe = Join-Path $Dir "$Product.old.exe"
$LicenseFile = Join-Path $Dir 'LICENSE.txt'
$NoticesFile = Join-Path $Dir 'THIRD-PARTY-LICENSES.txt'
$StartedFile = Join-Path $Dir 'started.txt'
$ReleaseFile = Join-Path $Dir 'release.txt'
# The command line the app starts a Setup with: /NCRC, so that NSIS never shows the window of its
# own check.
$AsApp = '/S /NCRC /UPDATE'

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

# A stub notes that it started. With the argument "hold" it keeps running until release.txt is there.
function New-Stub([string]$Version) {
    $path = Join-Path $Root "stub$Version.exe"
    Add-Type -OutputAssembly $path -OutputType WindowsApplication -TypeDefinition @"
using System.IO;
using System.Reflection;
using System.Threading;
public static class Stub$Version
{
    public static void Main(string[] args)
    {
        string folder = Path.GetDirectoryName(Assembly.GetExecutingAssembly().Location);
        if (args.Length == 0)
        {
            File.AppendAllText(Path.Combine(folder, "started.txt"), "$Version");
            return;
        }
        for (int i = 0; i < 1200 && !File.Exists(Path.Combine(folder, "release.txt")); i++)
        {
            Thread.Sleep(50);
        }
    }
}
"@
    $path
}

# Setups differ in how long they keep trying; a step is a pause of 500 ms unless said otherwise.
# The license texts of a Setup name its version, to tell which one wrote them.
function New-Setup([string]$Name, [string]$Version, [string]$Stub, [string[]]$Defines) {
    $setup = Join-Path $Root "$Name.exe"
    $license = Join-Path $Root "license$Version.txt"
    $notices = Join-Path $Root "notices$Version.txt"
    [IO.File]::WriteAllText($license, "license $Version")
    [IO.File]::WriteAllText($notices, "notices $Version")
    $log = & $MakeNsis /V2 "/DPRODUCT_NAME=$Product" "/DVERSION=$Version" "/DPORTABLE_SRC=$Stub" `
        "/DOUT_SETUP=$setup" "/DICON_FILE=$Icon" "/DLICENSE_SRC=$license" `
        "/DTHIRD_PARTY_SRC=$notices" "/DAPP_MUTEX=$MutexName" "/DREG_KEY=$RegKey" `
        "/DUNINSTALL_KEY=$UninstallKey" $Defines $Script
    if ($LASTEXITCODE -ne 0) { throw "makensis failed: $($log -join [Environment]::NewLine)" }
    $setup
}

function Start-Program([string]$Path, [string]$Arguments) {
    $info = New-Object System.Diagnostics.ProcessStartInfo $Path, $Arguments
    $info.UseShellExecute = $false
    $info.EnvironmentVariables['TEMP'] = $SetupTemp
    $info.EnvironmentVariables['TMP'] = $SetupTemp
    $process = [System.Diagnostics.Process]::Start($info)
    $script:processes += $process
    $process
}

# The exit code, or 'timeout'. A silent installer must not show a window, so one is noted. Without
# /NCRC, NSIS shows its own "verifying installer" window, /S or not, when its check takes more than
# a second; a slow machine must not fail a case for that one.
function Wait-Program($Process) {
    $checks = $Process.StartInfo.Arguments -notmatch '/NCRC'
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not $Process.WaitForExit(100)) {
        $Process.Refresh()
        if (-not $Process.HasExited -and $Process.MainWindowHandle -ne [IntPtr]::Zero -and
            -not ($checks -and $Process.MainWindowTitle -like 'verifying installer*')) {
            $script:windowSeen = $true
        }
        if ($clock.Elapsed.TotalSeconds -gt 60) {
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

# Polls every 20 ms, for at most 20 seconds. A look that fails counts as "not yet": Test-Path can
# be refused for a file that is just being deleted.
function Wait-Until([scriptblock]$Condition) {
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while ($clock.Elapsed.TotalSeconds -lt 20) {
        try { if (& $Condition) { return $true } } catch { }
        Start-Sleep -Milliseconds 20
    }
    $false
}

# Waits for the installer to end, looking all the time whether the exe is there.
function Watch-Program($Process) {
    $looks = 0
    $missing = 0
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    while (-not $Process.HasExited -and $clock.Elapsed.TotalSeconds -lt 60) {
        for ($i = 0; $i -lt 100; $i++) {
            if (-not [IO.File]::Exists($Exe)) { $missing++ }
        }
        $looks += 100
    }
    $code = Wait-Program $Process
    Write-Host "     looked $looks times, exe missing $missing times"
    "watched $($looks -ge 1000), missing $missing, "
}

# Holds a file open while others may only do what $Share allows.
function Lock-File([string]$Path, [string]$Share) {
    [IO.File]::Open($Path, 'Open', 'Read', [IO.FileShare]$Share)
}

function New-Mutex([string]$Name) {
    New-Object System.Threading.Mutex($false, $Name)
}

function Test-Mutex([string]$Name) {
    $found = $null
    if ([System.Threading.Mutex]::TryOpenExisting($Name, [ref]$found)) {
        $found.Dispose()
        return $true
    }
    $false
}

# By name only: none was running before, and the temp folder can have a short and a long spelling.
function Get-StubProcess {
    @(Get-Process -Name $Product -ErrorAction SilentlyContinue)
}

function Wait-NoStub {
    [void](Wait-Until { @(Get-StubProcess).Count -eq 0 })
}

function Get-StartedText {
    try {
        if (Test-Path -LiteralPath $StartedFile) { return [IO.File]::ReadAllText($StartedFile) }
    } catch {
        return '?'
    }
    ''
}

# What the stubs wrote, one version for each start. Waits for $Expected and for the stubs to end, so
# that a second start shows; when nothing should start, gives a stub time to.
function Get-Started([string]$Expected) {
    if ($Expected) {
        [void](Wait-Until { (Get-StartedText) -eq $Expected })
        Start-Sleep -Milliseconds 300
    } else {
        Start-Sleep -Milliseconds 1500
    }
    Wait-NoStub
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
    if ([IO.File]::Exists($NewExe)) { $found += 'new' }
    if ([IO.File]::Exists($OldExe)) { $found += 'old' }
    if ($found.Count -eq 0) { return 'none' }
    $found -join '+'
}

function Get-Text([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return 'missing' }
    [IO.File]::ReadAllText($Path)
}

function Get-Texts {
    "license '$(Get-Text $LicenseFile)', notices '$(Get-Text $NoticesFile)'"
}

# The state of the installation after a run, as one line to compare.
function Get-State($ExitCode, [string]$ExpectStarted) {
    $started = Get-Started $ExpectStarted
    "exit $ExitCode, exe $(Get-ExeVersion), DisplayVersion $(Get-DisplayVersion), " +
        "started '$started', leftovers $(Get-Leftovers)"
}

# Version 1, freshly installed, with nothing left of the case before.
function Reset-Install {
    if (Test-Path -LiteralPath $Exe) { (Get-Item -LiteralPath $Exe).IsReadOnly = $false }
    Remove-Item -LiteralPath $NewExe, $OldExe, $LicenseFile, $NoticesFile, $StartedFile, $ReleaseFile `
        -Force -ErrorAction SilentlyContinue
    $code = Invoke-Program $Setup1 "/S /D=$Dir"
    if ($code -ne 0) { throw "installing version 1 ended with $code" }
}

function Test-Case([string]$Name, [string]$Expected, [scriptblock]$Body) {
    $script:windowSeen = $false
    try {
        Reset-Install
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
    # A case that broke off must not leave an installer at work in the next one.
    foreach ($process in $script:processes) {
        if (-not $process.WaitForExit(40000)) {
            $process.Kill()
            [void]$process.WaitForExit(5000)
        }
    }
    $script:processes = @()
    Wait-NoStub
}

# The files and keys of this run, and whether they could be removed within a few seconds.
function Remove-Everything {
    $paths = "HKCU:\$RegKey", "HKCU:\$UninstallKey", $StartMenu, $Root
    for ($try = 0; $try -lt 20; $try++) {
        $left = @($paths | Where-Object { Test-Path -LiteralPath $_ })
        if ($left.Count -eq 0) { return }
        foreach ($path in $left) {
            Remove-Item -LiteralPath $path -Recurse -Force -ErrorAction SilentlyContinue
        }
        Start-Sleep -Milliseconds 250
    }
    foreach ($path in @($paths | Where-Object { Test-Path -LiteralPath $_ })) {
        $script:failed++
        Write-Host "FAIL the clean-up left $path"
    }
}

$clock = [System.Diagnostics.Stopwatch]::StartNew()
try {
    New-Item -ItemType Directory -Path $Root, $SetupTemp | Out-Null
    $Stub1 = New-Stub '1'
    $Stub2 = New-Stub '2'
    # The same program with 2 MB behind it, so that a write can fail half way.
    $BigStub = Join-Path $Root 'big.exe'
    [IO.File]::WriteAllBytes($BigStub, [IO.File]::ReadAllBytes($Stub2) + (New-Object byte[] (2MB)))

    $quick = '/DWAIT_STEPS=6', '/DSWAP_STEPS=4'
    $patient = '/DWAIT_STEPS=60', '/DSWAP_STEPS=60'
    $Setup1 = New-Setup 'Setup1' '1' $Stub1 $quick
    $Setup2 = New-Setup 'Setup2' '2' $Stub2 $quick
    $Patient1 = New-Setup 'Patient1' '1' $Stub1 $patient
    $Patient2 = New-Setup 'Patient2' '2' $Stub2 $patient
    # One pause of 5 seconds, so that the app can close during the last one.
    $LastLook = New-Setup 'LastLook' '2' $Stub2 '/DWAIT_STEPS=1', '/DSTEP_MS=5000', '/DSWAP_STEPS=4'
    # Gives the swap up after 3 seconds and then tries to start the app for half a minute.
    $LongStart = New-Setup 'LongStart' '2' $Stub2 '/DWAIT_STEPS=6', '/DSWAP_STEPS=6', '/DSTART_STEPS=60'
    $Big2 = New-Setup 'Big2' '2' $BigStub $quick

    Test-Case 'a plain install starts nothing' `
        "exit 0, exe 1, DisplayVersion 1, started '', leftovers none" {
        $code = Invoke-Program $Setup1 "/S /D=$Dir"
        Get-State $code ''
    }

    Test-Case 'without /UPDATE a running app stops the setup and the uninstaller' `
        "setup 2, uninstaller 2, exe 1, DisplayVersion 1, started '', leftovers none" {
        $uninstaller = Join-Path $Root 'un.exe'
        Copy-Item -LiteralPath (Join-Path $Dir 'Uninstall.exe') -Destination $uninstaller -Force
        $mutex = New-Mutex $MutexName
        try {
            $setup = Invoke-Program $Setup2 '/S'
            $uninstall = Invoke-Program $uninstaller "/S _?=$Dir"
        } finally {
            $mutex.Dispose()
        }
        $state = (Get-State 0 '') -replace '^exit 0, ', ''
        "setup $setup, uninstaller $uninstall, $state"
    }

    Test-Case 'an update replaces the exe, which is there all the time, and starts it' `
        "watched True, missing 0, exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        $setup = Start-Program $Patient2 $AsApp
        $watched = Watch-Program $setup
        "$watched$(Get-State $setup.ExitCode '2')"
    }

    # With the app running, the update mode would end with 3 and the plain one with 2.
    Test-Case 'only exactly /UPDATE starts the update mode' `
        "2 2 2 2, exit 0, exe 1, DisplayVersion 1, started '', leftovers none" {
        $mutex = New-Mutex $MutexName
        try {
            $codes = foreach ($argument in '/UPDATER', '/UPDATE=1', '/UPDATE/X', '/update') {
                Invoke-Program $Setup2 "/S $argument"
            }
        } finally {
            $mutex.Dispose()
        }
        "$($codes -join ' '), $(Get-State 0 '')"
    }

    Test-Case '/UPDATE is silent without /S' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        $code = Invoke-Program $Setup2 '/UPDATE'
        Get-State $code '2'
    }

    Test-Case 'the update waits for the app to close' `
        "waited True, exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        $mutex = New-Mutex $MutexName
        try {
            $setup = Start-Program $Patient2 $AsApp
            Start-Sleep -Milliseconds 1500
            $waited = -not $setup.HasExited
        } finally {
            $mutex.Dispose()
        }
        $code = Wait-Program $setup
        "waited $waited, $(Get-State $code '2')"
    }

    Test-Case 'an app that closes during the last pause is still seen' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        $mutex = New-Mutex $MutexName
        try {
            $setup = Start-Program $LastLook $AsApp
            # The installer has its own mutex just before it first asks for the one of the app.
            if (-not (Wait-Until { Test-Mutex "$MutexName.setup" })) { Write-Host '     no setup mutex' }
            Start-Sleep -Milliseconds 1000
        } finally {
            $mutex.Dispose()
        }
        $code = Wait-Program $setup
        Get-State $code '2'
    }

    Test-Case 'the app never closes: nothing changes and nothing starts' `
        "exit 3, exe 1, DisplayVersion 1, started '', leftovers none" {
        $mutex = New-Mutex $MutexName
        try {
            $code = Invoke-Program $Setup2 $AsApp
            Get-State $code ''
        } finally {
            $mutex.Dispose()
        }
    }

    Test-Case 'while another update is at work, a second one does nothing' `
        "update 3, exit 0, exe 1, DisplayVersion 1, started '', leftovers none" {
        $mutex = New-Mutex "$MutexName.setup"
        try {
            $update = Invoke-Program $Setup2 $AsApp
            $plain = Invoke-Program $Setup1 '/S'
        } finally {
            $mutex.Dispose()
        }
        "update $update, $(Get-State $plain '')"
    }

    # The first one is at the swap, held up by the exe, when the second one arrives. The lock is let
    # go at four moments of the 500 ms between two tries.
    Test-Case 'two updates at once: one swaps the exe and starts it once' `
        ((0, 125, 250, 375 | ForEach-Object {
            "second 3, exit 0, exe 2, DisplayVersion 2, started '2', leftovers none"
        }) -join ' | ') {
        $runs = foreach ($offset in 0, 125, 250, 375) {
            Reset-Install
            $lock = Lock-File $Exe 'Read'
            try {
                $first = Start-Program $Patient2 $AsApp
                if (-not (Wait-Until { Test-Path -LiteralPath $NewExe })) { throw 'no new exe' }
                $second = Start-Program $Patient1 $AsApp
                # It ends at once; if it does not, both go on once the lock is gone.
                [void]$second.WaitForExit(15000)
                Start-Sleep -Milliseconds $offset
            } finally {
                $lock.Dispose()
            }
            $code = Wait-Program $first
            $other = Wait-Program $second
            "second $other, $(Get-State $code '2')"
        }
        $runs -join ' | '
    }

    # Not FileShare.None: that also forbids running the exe, so version 1 could not be started.
    Test-Case 'the exe cannot be replaced: the old version stays and starts' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers none" {
        $lock = Lock-File $Exe 'Read'
        try {
            $code = Invoke-Program $Setup2 $AsApp
            $started = Get-Started '1'
        } finally {
            $lock.Dispose()
        }
        Get-State $code $started
    }

    Test-Case 'a closed app that is still unloading is waited for' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        $old = Start-Program $Exe 'hold'
        try {
            $setup = Start-Program $Patient2 $AsApp
            if (-not (Wait-Until { Test-Path -LiteralPath $NewExe })) { throw 'no new exe' }
            Start-Sleep -Milliseconds 1500
        } finally {
            [IO.File]::WriteAllText($ReleaseFile, '')
        }
        [void]$old.WaitForExit(10000)
        $code = Wait-Program $setup
        Get-State $code '2'
    }

    Test-Case 'a read-only exe is replaced too' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        (Get-Item -LiteralPath $Exe).IsReadOnly = $true
        # Without /NCRC, as somebody would type it.
        $code = Invoke-Program $Setup2 '/S /UPDATE'
        Get-State $code '2'
    }

    Test-Case 'writing the new exe is tried again' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        [IO.File]::WriteAllText($NewExe, 'not a program')
        $lock = Lock-File $NewExe 'Read, Delete'
        try {
            $setup = Start-Program $Patient2 $AsApp
            if (-not (Wait-Until { Test-Mutex "$MutexName.setup" })) { Write-Host '     no setup mutex' }
            Start-Sleep -Milliseconds 1500
        } finally {
            $lock.Dispose()
        }
        $code = Wait-Program $setup
        Get-State $code '2'
    }

    Test-Case 'the new exe cannot be written: the exe is left alone' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers none" {
        # Writing is refused, renaming and deleting are not: an ignored write error would
        # move this file into the place of the exe.
        [IO.File]::WriteAllText($NewExe, 'not a program')
        $lock = Lock-File $NewExe 'Read, Delete'
        try {
            $code = Invoke-Program $Setup2 $AsApp
            $started = Get-Started '1'
        } finally {
            $lock.Dispose()
        }
        Get-State $code $started
    }

    # A locked range beyond the end of the file: writing works until it gets there.
    Test-Case 'a write error half way: the exe is left alone' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers none" {
        [IO.File]::WriteAllText($NewExe, '')
        $lock = Lock-File $NewExe 'ReadWrite, Delete'
        try {
            $lock.Lock(1MB, 64MB)
            $code = Invoke-Program $Big2 $AsApp
            $written = (Get-Item -LiteralPath $NewExe -ErrorAction SilentlyContinue)
            if ($written) { Write-Host "     the new exe got to $($written.Length) bytes" }
            $started = Get-Started '1'
        } finally {
            $lock.Dispose()
        }
        Get-State $code $started
    }

    # Others may read and write the new exe but not move it.
    Test-Case 'the new exe cannot take its place: the exe is there all the time' `
        "watched True, missing 0, exit 4, exe 1, DisplayVersion 1, started '1', leftovers new" {
        [IO.File]::WriteAllText($NewExe, 'not a program')
        $lock = Lock-File $NewExe 'ReadWrite'
        try {
            $setup = Start-Program $Setup2 $AsApp
            $watched = Watch-Program $setup
            "$watched$(Get-State $setup.ExitCode '1')"
        } finally {
            $lock.Dispose()
        }
    }

    # New files in the folder cannot be opened again for writing, so their contents cannot be
    # flushed. Writing them and moving them still works.
    Test-Case 'contents that cannot be put on the disk are not moved into place' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers none" {
        $user = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
        [void](& icacls $Dir /deny "*${user}:(OI)(IO)(WD)")
        if ($LASTEXITCODE -ne 0) { throw 'icacls could not deny' }
        try {
            $code = Invoke-Program $Setup2 $AsApp
            Get-State $code '1'
        } finally {
            [void](& icacls $Dir /remove:d "*$user" /T)
        }
    }

    # The exe is held so that the move waits. Then somebody opens the new exe who shares reading and
    # deleting only: it cannot be opened for writing again, but it can still be moved.
    Test-Case 'a program that opens the new exe after the flush cannot stop the update' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        $lock = Lock-File $Exe 'Read'
        $late = $null
        try {
            $setup = Start-Program $Patient2 $AsApp
            $length = (Get-Item -LiteralPath $Stub2).Length
            $written = Wait-Until { (Get-Item -LiteralPath $NewExe).Length -eq $length }
            if (-not $written) { throw 'no new exe' }
            # The flush comes right after the write; nothing outside shows that it is done.
            Start-Sleep -Milliseconds 2000
            $late = Lock-File $NewExe 'Read, Delete'
            $lock.Dispose()
            $code = Wait-Program $setup
            Get-State $code '2'
        } finally {
            $lock.Dispose()
            if ($late) { $late.Dispose() }
        }
    }

    Test-Case 'the app is opened between two tries: nothing changes' `
        "exit 3, exe 1, DisplayVersion 1, started '', leftovers none" {
        $lock = Lock-File $Exe 'Read'
        $mutex = $null
        try {
            $setup = Start-Program $Patient2 $AsApp
            if (-not (Wait-Until { Test-Path -LiteralPath $NewExe })) { throw 'no new exe' }
            $mutex = New-Mutex $MutexName
            Start-Sleep -Milliseconds 100
            $lock.Dispose()
            $code = Wait-Program $setup
            Get-State $code ''
        } finally {
            $lock.Dispose()
            if ($mutex) { $mutex.Dispose() }
        }
    }

    # FileShare.None: the exe can neither be replaced nor run. The new exe is removed right before
    # the first try to start, so its going is the sign to let the exe go. One is there before the
    # installer starts: a slow look cannot miss the few seconds in which it would else exist.
    Test-Case 'starting the app is tried again' `
        "exit 4, exe 1, DisplayVersion 1, started '1', leftovers none" {
        [IO.File]::WriteAllText($NewExe, 'not a program')
        $lock = Lock-File $Exe 'None'
        try {
            $setup = Start-Program $LongStart $AsApp
            if (-not (Wait-Until { -not (Test-Path -LiteralPath $NewExe) })) { throw 'new exe stayed' }
            Start-Sleep -Milliseconds 1500
        } finally {
            $lock.Dispose()
        }
        $code = Wait-Program $setup
        Get-State $code '1'
    }

    Test-Case 'starting again never opens a second copy' `
        "exit 4, exe 1, DisplayVersion 1, started '', leftovers none" {
        [IO.File]::WriteAllText($NewExe, 'not a program')
        $lock = Lock-File $Exe 'None'
        $mutex = $null
        try {
            $setup = Start-Program $LongStart $AsApp
            if (-not (Wait-Until { -not (Test-Path -LiteralPath $NewExe) })) { throw 'new exe stayed' }
            $mutex = New-Mutex $MutexName
            Start-Sleep -Milliseconds 100
            $lock.Dispose()
            $code = Wait-Program $setup
            Get-State $code ''
        } finally {
            $lock.Dispose()
            if ($mutex) { $mutex.Dispose() }
        }
    }

    # The new exe is written and cannot be moved, so the installer is in the middle of the swap.
    Test-Case 'killed in the middle of the swap, the exe still starts and can be updated' `
        "written True, exe 1, started '1', then exit 0, exe 2, DisplayVersion 2, started '2', leftovers none" {
        [IO.File]::WriteAllText($NewExe, 'not a program')
        $lock = Lock-File $NewExe 'ReadWrite'
        try {
            $setup = Start-Program $Patient2 $AsApp
            $length = (Get-Item -LiteralPath $Stub2).Length
            $written = Wait-Until { (Get-Item -LiteralPath $NewExe).Length -eq $length }
            Start-Sleep -Milliseconds 1000
            $setup.Kill()
            [void]$setup.WaitForExit(5000)
        } finally {
            $lock.Dispose()
        }
        $version = Get-ExeVersion
        if ($version -ne 'missing') {
            [void]$(Start-Program $Exe '').WaitForExit(10000)
        }
        $first = "written $written, exe $version, started '$(Get-StartedText)'"
        Remove-Item -LiteralPath $StartedFile -ErrorAction SilentlyContinue
        $code = Invoke-Program $Setup2 $AsApp
        "$first, then $(Get-State $code '2')"
    }

    Test-Case 'a plain install puts the license texts beside the exe' `
        "license 'license 1', notices 'notices 1'" {
        Get-Texts
    }

    Test-Case 'an update of an installation without license texts adds them' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none, license 'license 2', notices 'notices 2'" {
        # As a Setup from before the texts left it.
        Remove-Item -LiteralPath $LicenseFile, $NoticesFile -Force -ErrorAction SilentlyContinue
        $code = Invoke-Program $Setup2 $AsApp
        "$(Get-State $code '2'), $(Get-Texts)"
    }

    Test-Case 'a license text that is held does not stop the update' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none, license 'license 1', notices 'notices 2'" {
        $lock = Lock-File $LicenseFile 'None'
        try {
            $code = Invoke-Program $Setup2 $AsApp
            $state = Get-State $code '2'
        } finally {
            $lock.Dispose()
        }
        "$state, $(Get-Texts)"
    }

    Test-Case 'a license text that is read-only does not stop the update' `
        "exit 0, exe 2, DisplayVersion 2, started '2', leftovers none, license 'license 2', notices 'notices 1'" {
        (Get-Item -LiteralPath $NoticesFile).IsReadOnly = $true
        $code = Invoke-Program $Setup2 $AsApp
        "$(Get-State $code '2'), $(Get-Texts)"
    }

    Test-Case 'uninstall also removes left-over exes and the license texts' `
        'texts True True, exit 0, folder False, registry False False, start menu False' {
        Copy-Item -LiteralPath $Stub1 -Destination $OldExe
        Copy-Item -LiteralPath $Stub1 -Destination $NewExe
        $texts = "texts $(Test-Path -LiteralPath $LicenseFile) $(Test-Path -LiteralPath $NoticesFile)"
        # Run a copy with _?= so that the uninstaller itself is waited for.
        $uninstaller = Join-Path $Root 'un.exe'
        Copy-Item -LiteralPath (Join-Path $Dir 'Uninstall.exe') -Destination $uninstaller -Force
        $code = Invoke-Program $uninstaller "/S _?=$Dir"
        # Without the folder, nothing of them is left.
        "$texts, exit $code, folder $(Test-Path -LiteralPath $Dir), " +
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
    Wait-NoStub
    Get-StubProcess | Stop-Process -Force -ErrorAction SilentlyContinue
    Remove-Everything
}

Write-Host "$([int]$clock.Elapsed.TotalSeconds) s"
if ($script:failed -gt 0) {
    Write-Host "$($script:failed) failed"
    exit 1
}
exit 0
