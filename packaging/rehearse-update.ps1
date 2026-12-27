# Rehearses a real update on this machine, from 9.0.0 to 9.0.1, with Windows PowerShell 5.1.
#
#   rehearse-update.ps1 -Build -Minisign <minisign.exe>   both versions, their Setups and signatures
#   rehearse-update.ps1 -Serve [-WrongKey] [-Seconds 20]  the release server, in a window of its own
#   rehearse-update.ps1 -Start                            installs 9.0.0 if needed and opens it
#   rehearse-update.ps1 -Cleanup                          removes all of it again
#
# The builds use the cargo feature update-rehearsal: their storage folder, mutex and registry keys end
# in "-rehearsal", and they ask only the server on 127.0.0.1. A real installation is never touched.
[CmdletBinding(DefaultParameterSetName = 'Start')]
param(
    [Parameter(Mandatory = $true, ParameterSetName = 'Build')][switch]$Build,
    [Parameter(Mandatory = $true, ParameterSetName = 'Build')][string]$Minisign,
    [Parameter(ParameterSetName = 'Build')][string]$MakeNsis = "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe",

    [Parameter(Mandatory = $true, ParameterSetName = 'Serve')][switch]$Serve,
    # Signs with a key the app does not know.
    [Parameter(ParameterSetName = 'Serve')][switch]$WrongKey,
    # How long the download of the Setup takes.
    [Parameter(ParameterSetName = 'Serve')][ValidateRange(0, 600)][int]$Seconds = 0,
    # The server ends by itself after this time.
    [Parameter(ParameterSetName = 'Serve')][ValidateRange(1, 240)][int]$Minutes = 60,

    [Parameter(ParameterSetName = 'Start')][switch]$Start,
    [Parameter(Mandatory = $true, ParameterSetName = 'Cleanup')][switch]$Cleanup
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$Old = '9.0.0'
$New = '9.0.1'
$Port = 47390
$Product = 'GitHub Contribution Filler Rehearsal'
$Mutex = 'com.thuantran.github-contribution-filler.desktop-rehearsal'
$RegKey = 'Software\GitHubContributionFiller-rehearsal'
$UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\GitHubContributionFiller-rehearsal'
$Storage = Join-Path $env:APPDATA 'com.thuantran.github-contribution-filler-rehearsal'
# Where this build would create a repository; only there after somebody made one.
$Repositories = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'ContributionFiller-rehearsal'

$Repo = Split-Path $PSScriptRoot -Parent
$Root = Join-Path $Repo 'target\rehearsal'
$Files = Join-Path $Root 'files'
# Not the default folder: an update must stay in the folder the person chose.
$Dir = Join-Path $Root 'chosen folder'
$Exe = Join-Path $Dir "$Product.exe"

function Get-SetupPath([string]$Version) {
    Join-Path $Files "GitHub-Contribution-Filler-Setup-$Version.exe"
}

function Invoke-Native([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program ended with exit code $LASTEXITCODE" }
}

function Invoke-Setup([string]$Program, [string]$Arguments) {
    $process = Start-Process -FilePath $Program -ArgumentList $Arguments -PassThru
    if (-not $process.WaitForExit(120000)) { throw "$Program does not end" }
    if ($process.ExitCode -ne 0) { throw "$Program ended with exit code $($process.ExitCode)" }
}

function Stop-IfRunning {
    if (Get-Process -Name $Product -ErrorAction SilentlyContinue) {
        throw "Close $Product first"
    }
}

function New-Key([string]$Name) {
    $public = Join-Path $Root "$Name.pub"
    # -E: the app knows Ed25519 keys only. -W: no password, the key is worth nothing.
    Invoke-Native $Minisign @('-G', '-E', '-W', '-f', '-p', $public, '-s', (Join-Path $Root "$Name.key"))
}

function Invoke-Build {
    foreach ($tool in $Minisign, $MakeNsis) {
        if (-not (Test-Path -LiteralPath $tool -PathType Leaf)) { throw "No such program: $tool" }
    }
    New-Item -ItemType Directory -Force $Files | Out-Null
    $target = Join-Path $Root 'cargo'
    foreach ($version in $Old, $New) {
        $env:UPDATE_REHEARSAL_VERSION = $version
        try {
            Push-Location $Repo
            # As a release, but without the link-time optimisation that takes minutes.
            Invoke-Native 'cargo' @('build', '--release', '--locked', '-p', 'git-canvas-desktop',
                '--features', 'update-rehearsal', '--target-dir', $target,
                '--config', 'profile.release.lto=false', '--config', 'profile.release.codegen-units=16')
        } finally {
            Pop-Location
            Remove-Item Env:\UPDATE_REHEARSAL_VERSION
        }
        $portable = Join-Path $Root "app-$version.exe"
        Copy-Item -LiteralPath (Join-Path $target 'release\git-canvas-desktop.exe') $portable -Force
        Invoke-Native $MakeNsis @('/V2', "/DPRODUCT_NAME=$Product", "/DVERSION=$version",
            "/DPORTABLE_SRC=$portable", "/DOUT_SETUP=$(Get-SetupPath $version)",
            "/DICON_FILE=$(Join-Path $Repo 'build\icon.ico')", "/DREPO_ROOT=$Repo",
            "/DLICENSE_SRC=$(Join-Path $Repo 'LICENSE')",
            "/DTHIRD_PARTY_SRC=$(Join-Path $Repo 'THIRD-PARTY-LICENSES.txt')",
            "/DAPP_MUTEX=$Mutex", "/DREG_KEY=$RegKey", "/DUNINSTALL_KEY=$UninstallKey",
            (Join-Path $PSScriptRoot 'installer.nsi'))
    }
    $setup = Get-SetupPath $New
    foreach ($name in 'known', 'unknown') {
        New-Key $name
        Invoke-Native $Minisign @('-S', '-W', '-s', (Join-Path $Root "$name.key"),
            '-t', "git-canvas setup $New", '-x', (Join-Path $Files "$name.minisig"), '-m', $setup)
    }
    Write-Output "Built $Old and $New in $Root"
}

function Get-Feed {
    $setup = Split-Path (Get-SetupPath $New) -Leaf
    $size = (Get-Item -LiteralPath (Get-SetupPath $New)).Length
    $notes = Join-Path $Repo 'docs\releases\1.1.0.md'
    $body = [IO.File]::ReadAllText($notes, [Text.Encoding]::UTF8)
    @{
        tag_name = "v$New"; draft = $false; prerelease = $false; body = $body
        assets = @(
            @{ name = $setup; state = 'uploaded'; size = $size },
            @{ name = "$setup.minisig"; state = 'uploaded'; size = 300 }
        )
    } | ConvertTo-Json -Depth 4
}

function Send-Answer([IO.Stream]$Stream, [byte[]]$Body, [string]$Status, [int]$Over) {
    $head = "HTTP/1.1 $Status`r`nContent-Length: $($Body.Length)`r`nConnection: close`r`n`r`n"
    $bytes = [Text.Encoding]::ASCII.GetBytes($head)
    $Stream.Write($bytes, 0, $bytes.Length)
    $parts = [Math]::Max(1, $Over * 10)
    $size = [int][Math]::Ceiling([Math]::Max(1, $Body.Length) / $parts)
    for ($at = 0; $at -lt $Body.Length; $at += $size) {
        $Stream.Write($Body, $at, [Math]::Min($size, $Body.Length - $at))
        if ($Over -gt 0) { Start-Sleep -Milliseconds 100 }
    }
}

function Invoke-Serve {
    $setup = Split-Path (Get-SetupPath $New) -Leaf
    $signature = if ($WrongKey) { 'unknown.minisig' } else { 'known.minisig' }
    $listener = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Loopback), $Port
    $listener.Start()
    Write-Output "Serving $New on 127.0.0.1:$Port with $signature for $Minutes minutes. Ctrl+C ends it."
    $end = (Get-Date).AddMinutes($Minutes)
    try {
        while ((Get-Date) -lt $end) {
            if (-not $listener.Pending()) {
                Start-Sleep -Milliseconds 20
                continue
            }
            $client = $listener.AcceptTcpClient()
            try {
                $client.ReceiveTimeout = 5000
                $client.SendTimeout = 5000
                $stream = $client.GetStream()
                $reader = New-Object IO.StreamReader $stream, ([Text.Encoding]::ASCII)
                $path = ([string]$reader.ReadLine()).Split(' ')[1]
                # The rest of the request; a header block has far fewer lines.
                for ($i = 0; $i -lt 100 -and $reader.ReadLine(); $i++) { }
                Write-Output "$(Get-Date -Format HH:mm:ss) $path"
                switch ($path) {
                    '/feed' {
                        Send-Answer $stream ([Text.Encoding]::UTF8.GetBytes((Get-Feed))) '200 OK' 0
                    }
                    "/files/v$New/$setup" {
                        Send-Answer $stream ([IO.File]::ReadAllBytes((Get-SetupPath $New))) '200 OK' $Seconds
                    }
                    "/files/v$New/$setup.minisig" {
                        Send-Answer $stream ([IO.File]::ReadAllBytes((Join-Path $Files $signature))) '200 OK' 0
                    }
                    default { Send-Answer $stream (New-Object byte[] 0) '404 Not Found' 0 }
                }
            } catch {
                # The app may hang up at any time, for example after Cancel.
                Write-Output "$(Get-Date -Format HH:mm:ss) ended early: $($_.Exception.Message)"
            } finally {
                $client.Dispose()
            }
        }
    } finally {
        $listener.Stop()
    }
}

function Invoke-Start {
    Stop-IfRunning
    if (-not (Test-Path -LiteralPath $Exe)) {
        # /D= comes last and takes no quotes.
        Invoke-Setup (Get-SetupPath $Old) "/S /D=$Dir"
    }
    # The installer hands these on to the version it opens.
    $env:UPDATE_REHEARSAL_FEED = "http://127.0.0.1:$Port/feed"
    $env:UPDATE_REHEARSAL_FILES = "http://127.0.0.1:$Port/files"
    $env:UPDATE_REHEARSAL_KEY = (Get-Content -LiteralPath (Join-Path $Root 'known.pub'))[1].Trim()
    Start-Process -FilePath $Exe
}

function Invoke-Cleanup {
    Stop-IfRunning
    $uninstaller = Join-Path $Dir 'Uninstall.exe'
    if (Test-Path -LiteralPath $uninstaller) {
        # With _?= it runs in place, so that its end can be waited for.
        Invoke-Setup $uninstaller "/S _?=$Dir"
    }
    foreach ($key in "HKCU:\$RegKey", "HKCU:\$UninstallKey") {
        if (Test-Path -LiteralPath $key) { throw "The uninstaller left $key behind" }
    }
    # Only folders of the rehearsal.
    foreach ($folder in $Storage, $Root) {
        if ($folder -notlike '*rehearsal') { throw "Not a folder of the rehearsal: $folder" }
        if (Test-Path -LiteralPath $folder) { Remove-Item -LiteralPath $folder -Recurse -Force }
    }
    if (Test-Path -LiteralPath $Repositories) {
        Write-Output "Left for you to look at: $Repositories"
    } else {
        Write-Output 'Nothing of the rehearsal is left.'
    }
}

if ($Build) { Invoke-Build }
elseif ($Serve) { Invoke-Serve }
elseif ($Cleanup) { Invoke-Cleanup }
else { Invoke-Start }
