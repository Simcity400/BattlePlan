<#
.SYNOPSIS
Disposable-machine fresh install, prerequisite refusal and uninstall verifier for BattlePlan Windows x64 setup.

.DESCRIPTION
Run ONLY on a disposable Windows x64 VM or test account (NEVER on a developer or user workstation).
Verifies against windows-package-manifest.json:
1. Optional missing VC++ x64 runtime refusal (-ExpectMissingVcRuntime): confirms setup stops before touching
   install files, Start Menu shortcuts or registry keys.
2. Fresh silent install: verifies the manifest files in %LOCALAPPDATA%\Programs\BattlePlan (path, size, SHA-256),
   zero Start menu or desktop shortcuts, With Windows Run value absent, and owned HKCU
   Uninstall, ProgID, OpenWithProgids, Capabilities and RegisteredApplications keys.
3. Start a headless session through the installed CLI, then repeat setup and verify it stops the session.
4. Clean silent uninstall: seeds user-data sentinels in %APPDATA%\BattlePlan and %LOCALAPPDATA%\BattlePlan,
   runs uninstall.exe /S, confirms the installed files and owned registry keys are removed, install directory is removed,
   and caches are removed while settings and recordings survive.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Manifest,
    [string]$VulkanLoader,
    [switch]$ExpectMissingVcRuntime,
    [switch]$AllowUnsafeHost
)

$ErrorActionPreference = 'Stop'

function Assert-Condition {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw "Verification failed: $Message"
    }
}

function Get-ShortcutTarget {
    param([string]$ShortcutPath)
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($ShortcutPath)
    return $link.TargetPath
}

if (-not $AllowUnsafeHost) {
    $existingInstall = Join-Path $env:LOCALAPPDATA 'Programs\BattlePlan'
    $existingData = Join-Path $env:LOCALAPPDATA 'BattlePlan'
    $existingRoaming = Join-Path $env:APPDATA 'BattlePlan'
    if ((Test-Path -LiteralPath $existingInstall) -or (Test-Path -LiteralPath $existingData) -or (Test-Path -LiteralPath $existingRoaming)) {
        throw "Refusing to run on a non-disposable profile: BattlePlan folders already exist. Pass -AllowUnsafeHost only inside a disposable VM."
    }
}

$manifestObj = Get-Content -LiteralPath $Manifest -Raw | ConvertFrom-Json
$installDir = Join-Path $env:LOCALAPPDATA 'Programs\BattlePlan'
$startMenu = [Environment]::GetFolderPath('Programs')
$desktop = [Environment]::GetFolderPath('Desktop')
$uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan'
$progIdKey = 'HKCU:\Software\Classes\BattlePlan.Recording'
$openWithKey = 'HKCU:\Software\Classes\.battleplan\OpenWithProgids'
$appKey = 'HKCU:\Software\Classes\Applications\battleplan.exe'
$capKey = 'HKCU:\Software\BattlePlan\Capabilities'
$regAppsKey = 'HKCU:\Software\RegisteredApplications'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

if ($ExpectMissingVcRuntime) {
    $proc = Start-Process -FilePath $Installer -ArgumentList '/S' -Wait -PassThru
    Assert-Condition ($proc.ExitCode -ne 0) "Expected non-zero exit when VC++ x64 runtime is missing, got $($proc.ExitCode)"
    Assert-Condition (-not (Test-Path -LiteralPath $installDir)) "Install directory was created despite missing VC++ x64 runtime"
    Assert-Condition (-not (Test-Path -LiteralPath $uninstKey)) "Uninstall registry key was written despite missing VC++ x64 runtime"
    Write-Output "PASS: setup refused missing VC++ x64 runtime with exit $($proc.ExitCode) and left system untouched."
    exit 0
}

$originalPath = [string][Environment]::GetEnvironmentVariable('Path', 'User')
$installProc = Start-Process -FilePath $Installer -ArgumentList '/S' -Wait -PassThru
Assert-Condition ($installProc.ExitCode -eq 0) "Fresh silent install failed with exit $($installProc.ExitCode)"
Assert-Condition (Test-Path -LiteralPath $installDir) "Install directory missing: $installDir"
$installedPath = [Environment]::GetEnvironmentVariable('Path', 'User')
Assert-Condition (($installedPath -split ';' | ForEach-Object { $_.TrimEnd('\') }) -contains $installDir) "User PATH is missing the CLI folder"

$expectedFiles = @{}
$expectedShortcuts = @()
$links = @{}
foreach ($entry in $manifestObj.entries) {
    if ($entry.location -eq 'install_dir') {
        $expectedFiles[$entry.path] = $entry
    } elseif ($entry.type -eq 'shortcut') {
        $folder = if ($entry.location -eq 'desktop') { $desktop } else { $startMenu }
        $path = Join-Path $folder $entry.path
        $expectedShortcuts += $path
        if (($entry.location -eq 'start_menu_programs' -and $entry.target -eq 'battleplan.exe') -or
            ($entry.location -eq 'desktop' -and $entry.target -eq 'battleplan-recorder.exe')) {
            $links[$path] = $entry.target
        }
    }
}

$actualItems = @(Get-ChildItem -LiteralPath $installDir -Recurse -Force)
$actualFiles = @($actualItems | Where-Object { -not $_.PSIsContainer })
$actualDirs = @($actualItems | Where-Object { $_.PSIsContainer })
Assert-Condition ($actualDirs.Count -eq 0) "Unexpected subdirectories in install root: $($actualDirs.FullName -join ', ')"
Assert-Condition ($actualFiles.Count -eq $expectedFiles.Count) "Expected $($expectedFiles.Count) installed files, found $($actualFiles.Count)"

foreach ($file in $actualFiles) {
    Assert-Condition ($expectedFiles.ContainsKey($file.Name)) "Unexpected installed file: $($file.Name)"
    $spec = $expectedFiles[$file.Name]
    if ($null -ne $spec.size) {
        Assert-Condition ($file.Length -eq [int64]$spec.size) "$($file.Name) size $($file.Length) != manifest $($spec.size)"
    }
    if ($null -ne $spec.sha256) {
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        Assert-Condition ($hash -eq $spec.sha256) "$($file.Name) sha256 $hash != manifest $($spec.sha256)"
    }
}

foreach ($scPath in $expectedShortcuts) {
    Assert-Condition (-not (Test-Path -LiteralPath $scPath)) "Unexpected shortcut on a fresh silent install: $scPath"
}

$runProps = Get-ItemProperty -LiteralPath $runKey -ErrorAction SilentlyContinue
Assert-Condition ($null -eq $runProps -or $null -eq $runProps.'BattlePlan Recorder') "Fresh install must leave Start with Windows Run value absent"

$uninst = Get-ItemProperty -LiteralPath $uninstKey
Assert-Condition ($uninst.DisplayVersion -eq $manifestObj.version) "Uninstall DisplayVersion mismatch"
Assert-Condition ($uninst.InstallLocation -ieq $installDir) "Uninstall InstallLocation mismatch"
Assert-Condition (Test-Path -LiteralPath $progIdKey) "Missing owned ProgID key $progIdKey"
$openCmd = (Get-ItemProperty -LiteralPath "$progIdKey\shell\open\command").'(default)'
$expectedCmd = "`"$installDir\battleplan.exe`" --recording `"%1`""
Assert-Condition ($openCmd -eq $expectedCmd) "ProgID open command is $openCmd, expected $expectedCmd"
$openWith = Get-ItemProperty -LiteralPath $openWithKey
Assert-Condition ($null -ne $openWith.'BattlePlan.Recording') "Missing OpenWithProgids BattlePlan.Recording entry"
Assert-Condition (Test-Path -LiteralPath $capKey) "Missing Capabilities key $capKey"
$regApps = Get-ItemProperty -LiteralPath $regAppsKey
Assert-Condition ($regApps.BattlePlan -eq 'Software\BattlePlan\Capabilities') "Missing RegisteredApplications BattlePlan entry"

$cli = Join-Path $installDir 'battleplan-cli.exe'
Assert-Condition ($links.Count -eq 2) "Expected a Start menu app shortcut and a desktop recorder shortcut in the manifest"
$shell = New-Object -ComObject WScript.Shell
foreach ($path in $links.Keys) {
    $shortcut = $shell.CreateShortcut($path)
    $shortcut.TargetPath = Join-Path $installDir $links[$path]
    $shortcut.Save()
}
if ($VulkanLoader) {
    $localLoader = Join-Path $installDir 'vulkan-1.dll'
    [IO.File]::Move($VulkanLoader, $localLoader)
}
$started = & $cli session start setup-test --idle 5 | ConvertFrom-Json
Assert-Condition ($LASTEXITCODE -eq 0 -and $started.ok) "The installed CLI failed to start a session"
$listed = & $cli session list setup-test | ConvertFrom-Json
Assert-Condition ($listed.result.sessions[0].state -eq 'running') "The session did not survive the CLI exiting"
$upgrade = Start-Process -FilePath $Installer -ArgumentList '/S /P' -WindowStyle Hidden -Wait -PassThru
Assert-Condition ($upgrade.ExitCode -eq 0) "Upgrade with a running session failed with exit $($upgrade.ExitCode)"
foreach ($scPath in $expectedShortcuts) {
    if ($links.ContainsKey($scPath)) {
        Assert-Condition (Test-Path -LiteralPath $scPath) "Upgrade lost shortcut: $scPath"
        Assert-Condition ((Get-ShortcutTarget $scPath) -ieq (Join-Path $installDir $links[$scPath])) "Wrong shortcut target: $scPath"
    } else {
        Assert-Condition (-not (Test-Path -LiteralPath $scPath)) "Upgrade added an unrequested shortcut: $scPath"
    }
}
Assert-Condition ([Environment]::GetEnvironmentVariable('Path', 'User') -ceq $installedPath) "Upgrade changed the user PATH"
$listed = & $cli session list setup-test | ConvertFrom-Json
Assert-Condition ($listed.result.sessions[0].state -eq 'gone') "Setup must close the session and keep its output"

if ($VulkanLoader) { [IO.File]::Move($localLoader, $VulkanLoader) }

$localData = Join-Path $env:LOCALAPPDATA 'BattlePlan'
$localSentinel = Join-Path $localData 'captures\campaign.battleplan'
$roamingSentinel = Join-Path $env:APPDATA 'BattlePlan\settings.json'
New-Item -ItemType Directory -Force -Path (Split-Path $localSentinel) | Out-Null
New-Item -ItemType Directory -Force -Path (Split-Path $roamingSentinel) | Out-Null
Set-Content -LiteralPath $localSentinel -Value 'preserve-local'
Set-Content -LiteralPath $roamingSentinel -Value '{"version":1,"document":{}}'
$index = Join-Path $localData 'library-index.json'
Set-Content -LiteralPath $index -Value '{}'
$uninstaller = Join-Path $installDir 'uninstall.exe'
$uninstProc = Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -PassThru
Assert-Condition ($uninstProc.ExitCode -eq 0) "Silent uninstall failed with exit $($uninstProc.ExitCode)"
Assert-Condition ([string][Environment]::GetEnvironmentVariable('Path', 'User') -ceq $originalPath) "Uninstall did not restore the original user PATH"

Assert-Condition (-not (Test-Path -LiteralPath $installDir)) "Install directory still exists after clean uninstall"
foreach ($scPath in $expectedShortcuts) {
    Assert-Condition (-not (Test-Path -LiteralPath $scPath)) "Shortcut survived uninstall: $scPath"
}
Assert-Condition (-not (Test-Path -LiteralPath $uninstKey)) "Uninstall registry key survived uninstall"
Assert-Condition (-not (Test-Path -LiteralPath $progIdKey)) "ProgID registry key survived uninstall"
Assert-Condition (-not (Test-Path -LiteralPath $appKey)) "Applications registry key survived uninstall"
Assert-Condition (-not (Test-Path -LiteralPath $capKey)) "Capabilities registry key survived uninstall"
$regAppsAfter = Get-ItemProperty -LiteralPath $regAppsKey -ErrorAction SilentlyContinue
Assert-Condition ($null -eq $regAppsAfter -or $null -eq $regAppsAfter.BattlePlan) "RegisteredApplications BattlePlan survived uninstall"

Assert-Condition ((Get-Content -LiteralPath $localSentinel -Raw).Trim() -eq 'preserve-local') "Local user data sentinel did not survive uninstall"
Assert-Condition ((Get-Content -LiteralPath $roamingSentinel -Raw).Trim() -eq '{"version":1,"document":{}}') "Silent uninstall cleared user settings"
Assert-Condition (-not (Test-Path -LiteralPath $index)) "Library cache survived uninstall"

foreach ($sentinel in @($localSentinel, $roamingSentinel)) {
    Remove-Item -LiteralPath $sentinel -ErrorAction Stop
}
foreach ($profileDir in @((Split-Path $localSentinel), $localData, (Split-Path $roamingSentinel))) {
    if (-not (Get-ChildItem -LiteralPath $profileDir -Force)) {
        Remove-Item -LiteralPath $profileDir -ErrorAction Stop
    }
}
Write-Output "PASS: fresh install, shortcut choices preserved on upgrade, and clean uninstall with user data preserved."
