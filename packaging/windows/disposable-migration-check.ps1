[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Manifest,
    [switch]$AllowUnsafeHost
)

$ErrorActionPreference = 'Stop'

function Assert-Condition {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw "Verification failed: $Message"
    }
}

function New-ShortcutFile {
    param([string]$Path, [string]$Target)
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($Path)
    $link.TargetPath = $Target
    $link.Save()
}

function Get-ShortcutTarget {
    param([string]$Path)
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($Path)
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
$label = $manifestObj.channel_label
$installDir = Join-Path $env:LOCALAPPDATA 'Programs\BattlePlan'
$legacyDir = Join-Path $env:LOCALAPPDATA 'BattlePlan'
$roamingDir = Join-Path $env:APPDATA 'BattlePlan'
$desktop = [Environment]::GetFolderPath('Desktop')
$programs = [Environment]::GetFolderPath('Programs')
$uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan'
$legacyTauriKey = 'HKCU:\Software\BattlePlan\BattlePlan'
$legacyProgId = 'BattlePlan.battleplan'
$legacyProgIdKey = "HKCU:\Software\Classes\$legacyProgId"
$extensionKey = 'HKCU:\Software\Classes\.battleplan'
$defaultProgId = 'LegacyBattlePlan.Recording'
$defaultProgIdKey = "HKCU:\Software\Classes\$defaultProgId"
$foreignProgIdKey = 'HKCU:\Software\Classes\ForeignApp.Recording'
$openWithKey = 'HKCU:\Software\Classes\.battleplan\OpenWithProgids'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

New-Item -ItemType Directory -Force -Path $legacyDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $legacyDir 'LICENSES') | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $legacyDir 'captures') | Out-Null
New-Item -ItemType Directory -Force -Path $roamingDir | Out-Null

Set-Content -LiteralPath (Join-Path $legacyDir 'replay-desktop.exe') -Value 'legacy-replay'
Set-Content -LiteralPath (Join-Path $legacyDir 'battleplan-recorder.exe') -Value 'legacy-recorder'
Set-Content -LiteralPath (Join-Path $legacyDir 'collector.dll') -Value 'legacy-collector'
Set-Content -LiteralPath (Join-Path $legacyDir 'WebView2Loader.dll') -Value 'legacy-loader'
Set-Content -LiteralPath (Join-Path $legacyDir 'LICENSES\SDL-LICENSE.txt') -Value 'legacy-sdl'
Set-Content -LiteralPath (Join-Path $legacyDir 'captures\campaign.battleplan') -Value 'user-recording'
Set-Content -LiteralPath (Join-Path $legacyDir 'updates.json') -Value '{"channel":"nightly"}'
Set-Content -LiteralPath (Join-Path $legacyDir 'recorder.json') -Value '{"startWithReplay":true}'
Set-Content -LiteralPath (Join-Path $roamingDir 'settings.json') -Value '{"channel":"Nightly"}'

New-Item -Path $uninstKey -Force | Out-Null
Set-ItemProperty -LiteralPath $uninstKey -Name 'InstallLocation' -Value $legacyDir
Set-ItemProperty -LiteralPath $uninstKey -Name 'DisplayVersion' -Value '0.1.0'
New-Item -Path $legacyTauriKey -Force | Out-Null
Set-ItemProperty -LiteralPath $legacyTauriKey -Name '(default)' -Value $legacyDir

$legacyOpenCmd = "`"$legacyDir\replay-desktop.exe`" `"%1`""
New-Item -Path "$legacyProgIdKey\shell\open\command" -Force | Out-Null
Set-ItemProperty -LiteralPath "$legacyProgIdKey\shell\open\command" -Name '(default)' -Value $legacyOpenCmd
New-Item -Path "$legacyProgIdKey\DefaultIcon" -Force | Out-Null
Set-ItemProperty -LiteralPath "$legacyProgIdKey\DefaultIcon" -Name '(default)' -Value "`"$legacyDir\replay-desktop.exe`",0"
New-Item -Path $openWithKey -Force | Out-Null
Set-ItemProperty -LiteralPath $openWithKey -Name '(default)' -Value ''
Set-ItemProperty -LiteralPath $openWithKey -Name $legacyProgId -Value ''
New-Item -Path "$defaultProgIdKey\shell\open\command" -Force | Out-Null
Set-ItemProperty -LiteralPath "$defaultProgIdKey\shell\open\command" -Name '(default)' -Value $legacyOpenCmd
Set-ItemProperty -LiteralPath $extensionKey -Name '(default)' -Value $defaultProgId

$foreignCmd = '"C:\Windows\System32\notepad.exe" "%1"'
New-Item -Path "$foreignProgIdKey\shell\open\command" -Force | Out-Null
Set-ItemProperty -LiteralPath "$foreignProgIdKey\shell\open\command" -Name '(default)' -Value $foreignCmd
Set-ItemProperty -LiteralPath $openWithKey -Name 'ForeignApp.Recording' -Value ''

New-Item -Path $runKey -Force | Out-Null
Set-ItemProperty -LiteralPath $runKey -Name 'BattlePlan Recorder' -Value "`"$legacyDir\battleplan-recorder.exe`""

$legacyDesktopLink = Join-Path $desktop 'Battle Plan.lnk'
New-ShortcutFile -Path $legacyDesktopLink -Target (Join-Path $legacyDir 'replay-desktop.exe')
$otherLabel = if ($label -eq 'Alpha') { 'Nightly' } else { 'Alpha' }
$foreignStartLink = Join-Path $programs "BattlePlan ($otherLabel).lnk"
$foreignRecorderLink = Join-Path $programs "BattlePlan Recorder ($label).lnk"
$foreignTarget = Join-Path $env:WINDIR 'System32\notepad.exe'
New-ShortcutFile -Path $foreignStartLink -Target $foreignTarget
New-ShortcutFile -Path $foreignRecorderLink -Target $foreignTarget

$proc = Start-Process -FilePath $Installer -ArgumentList '/S /P' -Wait -PassThru
Assert-Condition ($proc.ExitCode -eq 0) "Legacy upgrade failed with exit $($proc.ExitCode)"

Assert-Condition (Test-Path -LiteralPath (Join-Path $installDir 'battleplan.exe')) "Native W1 missing in $installDir"
Assert-Condition (-not (Test-Path -LiteralPath (Join-Path $legacyDir 'replay-desktop.exe'))) "Legacy replay-desktop.exe was not removed"
Assert-Condition (-not (Test-Path -LiteralPath (Join-Path $legacyDir 'WebView2Loader.dll'))) "Legacy WebView2Loader.dll was not removed"
Assert-Condition (-not (Test-Path -LiteralPath (Join-Path $legacyDir 'LICENSES'))) "Legacy LICENSES directory was not removed"
Assert-Condition ((Get-Content -LiteralPath (Join-Path $legacyDir 'captures\campaign.battleplan') -Raw).Trim() -eq 'user-recording') "User recording lost"
Assert-Condition ((Get-Content -LiteralPath (Join-Path $legacyDir 'updates.json') -Raw).Trim() -eq '{"channel":"nightly"}') "Shared updates.json lost"
Assert-Condition ((Get-Content -LiteralPath (Join-Path $legacyDir 'recorder.json') -Raw).Trim() -eq '{"startWithReplay":true}') "Tray prefs lost"
Assert-Condition ((Get-Content -LiteralPath (Join-Path $roamingDir 'settings.json') -Raw).Trim() -eq '{"channel":"Nightly"}') "Roaming settings lost"

$migratedLink = Join-Path $desktop "BattlePlan ($label).lnk"
Assert-Condition (Test-Path -LiteralPath $migratedLink) "Migrated desktop shortcut missing: $migratedLink"
Assert-Condition (-not (Test-Path -LiteralPath $legacyDesktopLink)) "Legacy shortcut survived successful migration"
Assert-Condition ((Get-ShortcutTarget -Path $migratedLink) -ieq (Join-Path $installDir 'battleplan.exe')) "Migrated desktop shortcut target mismatch"

$retargetedCmd = (Get-ItemProperty -LiteralPath "$legacyProgIdKey\shell\open\command").'(default)'
$expectedCmd = "`"$installDir\battleplan.exe`" --recording `"%1`""
Assert-Condition ($retargetedCmd -eq $expectedCmd) "Legacy ProgID command was not retargeted: $retargetedCmd"
$defaultCmd = (Get-Item -LiteralPath "$defaultProgIdKey\shell\open\command").GetValue('')
Assert-Condition ($defaultCmd -eq $expectedCmd) "Default ProgID command was not retargeted: $defaultCmd"
$foreignAfter = (Get-ItemProperty -LiteralPath "$foreignProgIdKey\shell\open\command").'(default)'
Assert-Condition ($foreignAfter -eq $foreignCmd) "Foreign ProgID was modified: $foreignAfter"

$runAfter = (Get-ItemProperty -LiteralPath $runKey).'BattlePlan Recorder'
Assert-Condition ($runAfter -eq "`"$installDir\battleplan-recorder.exe`" --startup") "Run value was not retargeted: $runAfter"

New-ShortcutFile -Path $migratedLink -Target $foreignTarget
New-ShortcutFile -Path $legacyDesktopLink -Target (Join-Path $installDir 'battleplan.exe')
$upgrade = Start-Process -FilePath $Installer -ArgumentList '/S /P' -WindowStyle Hidden -Wait -PassThru
Assert-Condition ($upgrade.ExitCode -eq 0) "Repeat upgrade failed with exit $($upgrade.ExitCode)"
Assert-Condition (Test-Path -LiteralPath $legacyDesktopLink) "A desktop name conflict removed the original shortcut"
foreach ($link in @($migratedLink, $foreignStartLink, $foreignRecorderLink)) {
    Assert-Condition ((Get-ShortcutTarget -Path $link) -ieq $foreignTarget) "Upgrade changed a foreign shortcut at $link"
}

$uninstProc = Start-Process -FilePath (Join-Path $installDir 'uninstall.exe') -ArgumentList '/S' -Wait -PassThru
Assert-Condition ($uninstProc.ExitCode -eq 0) "Uninstall failed with exit $($uninstProc.ExitCode)"
Assert-Condition (-not (Test-Path -LiteralPath $legacyDesktopLink)) "Owned desktop shortcut survived uninstall"
foreach ($link in @($migratedLink, $foreignStartLink, $foreignRecorderLink)) {
    Assert-Condition ((Get-ShortcutTarget -Path $link) -ieq $foreignTarget) "Uninstall changed a foreign shortcut at $link"
    Remove-Item -LiteralPath $link -ErrorAction Stop
}
Assert-Condition (-not (Test-Path -LiteralPath $legacyProgIdKey)) "Migrated owned ProgID survived uninstall"
Assert-Condition (-not (Test-Path -LiteralPath $defaultProgIdKey)) "Migrated default ProgID survived uninstall"
Assert-Condition (-not (Get-Item -LiteralPath $extensionKey).GetValue('')) "Uninstall left the default pointing to a removed ProgID"
Assert-Condition (Test-Path -LiteralPath $foreignProgIdKey) "Foreign ProgID was removed by uninstall"
Assert-Condition ((Get-Content -LiteralPath (Join-Path $legacyDir 'captures\campaign.battleplan') -Raw).Trim() -eq 'user-recording') "User recording lost on uninstall"
Assert-Condition ((Get-Content -LiteralPath (Join-Path $roamingDir 'settings.json') -Raw).Trim() -eq '{"channel":"Nightly"}') "Roaming settings lost on uninstall"

Remove-ItemProperty -LiteralPath $openWithKey -Name 'ForeignApp.Recording'
Remove-Item -LiteralPath $foreignProgIdKey -Recurse -ErrorAction Stop
foreach ($fixture in @('captures\campaign.battleplan', 'updates.json', 'recorder.json')) {
    Remove-Item -LiteralPath (Join-Path $legacyDir $fixture) -ErrorAction Stop
}
Remove-Item -LiteralPath (Join-Path $roamingDir 'settings.json') -ErrorAction Stop
foreach ($folder in @((Join-Path $legacyDir 'captures'), $legacyDir, $roamingDir)) {
    if (-not (Get-ChildItem -LiteralPath $folder -Force)) {
        Remove-Item -LiteralPath $folder -ErrorAction Stop
    }
}
Write-Output "PASS: legacy upgrade, association/shortcut retargeting, user-data preservation and clean uninstall verified."
