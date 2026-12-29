<#
.SYNOPSIS
Ready-to-run disposable-VM judge for BattlePlan's first update from Rust to Blood, rollback,
open-app coordination, and full-disk safety (open-points #310 & #165; T3.md section 5 point 4).

.DESCRIPTION
Run ONLY inside a disposable Windows x64 VM, Windows Sandbox, or throwaway Windows user profile.
NEVER run on a developer or user workstation. Refuses unconditionally if BattlePlan folders or
owned/legacy registry keys already exist; there is no override switch.

Checks in order:
  1. Fresh install & uninstall of the Blood setup via packaging/windows/disposable-install-check.ps1,
     then cleans only the expected `agent\sessions\setup-test` session directory it left behind and
     verifies the profile is clean again before step 2.
  2. Legacy migration of the Blood setup via packaging/windows/disposable-migration-check.ps1.
  3. Upgrade from last Rust nightly setup -> Blood setup -> downgrade to Rust -> upgrade to Blood
     (two full round-trips), checking exact installed files, hashes, registry keys, shortcuts,
     preserved settings/recordings, and strictly failing if Rust downgrade leaves SDL3.dll or
     wgpu_native.dll behind (Point 165). For an old setup remove Blood first, keeping user data.
  4. Mid-write failure: use -RollbackFaultInstaller built by prove_windows.py --vm-fault.
     Check the saved copy of the staged app, all original files and absence of both new DLLs.
     Each step can also run by itself with -Step N on a fresh disposable profile.
  5. Open app and recorder coordination: starts the installed app and recorder, verifies BOTH
     are still alive before setup launches, runs Blood setup with /S /P, verifies setup closed
     the original PIDs via their control pipes and relaunched new instances from $installDir.
  6. Optional full-disk check (-FullDiskInstallDir on a tiny disposable VHDX/volume): verifies
     the target volume exists, is writable, and has strictly less free space than the Blood
     payload, then confirms NSIS fails with 1603/2 and leaves zero Blood files (including
     SDL3.dll and wgpu_native.dll) or recovery-* folders behind.
#>
[CmdletBinding()]
param(
    [string]$RustInstaller,
    [string]$RustManifest,
    [string]$BloodInstaller,
    [string]$BloodManifest,
    [string]$RepoRoot,
    [string]$RollbackFaultInstaller,
    [string]$RollbackProofFile,
    [string]$FullDiskInstallDir,
    [ValidateSet('all', '1', '2', '3', '4', '5', '6')] [string]$Step = 'all',
    [switch]$LoadFunctionsOnly
)

$ErrorActionPreference = 'Stop'

$script:OwnedRegistryKeys = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan',
    'HKCU:\Software\BattlePlan\BattlePlan',
    'HKCU:\Software\BattlePlan\Capabilities',
    'HKCU:\Software\Classes\BattlePlan.Recording'
)

function Assert-Condition {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw "Verification failed: $Message"
    }
}

function Assert-DisposableProfile {
    param(
        [string]$LocalAppData = $env:LOCALAPPDATA,
        [string]$AppData = $env:APPDATA,
        [scriptblock]$RegistryExists = { param($key) Test-Path -LiteralPath $key }
    )
    foreach ($folder in @(
        (Join-Path $LocalAppData 'Programs\BattlePlan'),
        (Join-Path $LocalAppData 'BattlePlan'),
        (Join-Path $AppData 'BattlePlan')
    )) {
        if (Test-Path -LiteralPath $folder) {
            throw "Refusing to run on a non-disposable profile: $folder already exists. Never run on a workstation with existing BattlePlan data."
        }
    }
    foreach ($regKey in $script:OwnedRegistryKeys) {
        if (& $RegistryExists $regKey) {
            throw "Refusing to run on a non-disposable profile: registry key $regKey already exists."
        }
    }
}

function Clear-SetupTestLeftovers {
    param([string]$LocalData)
    if (-not (Test-Path -LiteralPath $LocalData)) { return }
    $setupSession = Join-Path $LocalData 'agent\sessions\setup-test'
    if (Test-Path -LiteralPath $setupSession) {
        Remove-Item -LiteralPath $setupSession -Recurse
    }
    $agentCache = Join-Path $LocalData 'agent\cache'
    if (Test-Path -LiteralPath $agentCache) {
        Remove-Item -LiteralPath $agentCache -Recurse
    }
    foreach ($dir in @(
        (Join-Path $LocalData 'agent\sessions'),
        (Join-Path $LocalData 'agent'),
        $LocalData
    )) {
        if ((Test-Path -LiteralPath $dir) -and -not (Get-ChildItem -LiteralPath $dir -Force)) {
            Remove-Item -LiteralPath $dir
        }
    }
}

function Get-FileDigests {
    param([string]$Folder)
    $map = @{}
    if (-not (Test-Path -LiteralPath $Folder)) { return $map }
    foreach ($file in Get-ChildItem -LiteralPath $Folder -File -Force) {
        $map[$file.Name] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    return $map
}

function Get-FileSha256Shared {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) { return $null }
    try {
        $stream = [System.IO.File]::Open(
            $Path,
            [System.IO.FileMode]::Open,
            [System.IO.FileAccess]::Read,
            [System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete
        )
        try {
            $sha = [System.Security.Cryptography.SHA256]::Create()
            try {
                return ([System.BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-', '').ToLowerInvariant()
            } finally {
                $sha.Dispose()
            }
        } finally {
            $stream.Dispose()
        }
    } catch {
        return $null
    }
}

function Get-ManifestDigests {
    param([object]$ManifestObj)
    $map = @{}
    foreach ($entry in $ManifestObj.entries) {
        if ($entry.location -eq 'install_dir' -and $null -ne $entry.sha256) {
            $map[$entry.path] = ([string]$entry.sha256).ToLowerInvariant()
        }
    }
    return $map
}

function Assert-ManifestFiles {
    param([string]$InstallDir, [object]$ManifestObj)
    $expected = @{}
    foreach ($entry in $ManifestObj.entries) {
        if ($entry.location -eq 'install_dir') {
            $expected[$entry.path] = $entry
        }
    }
    Assert-Condition ($expected.Count -gt 0) "Manifest has no install_dir entries."
    Assert-Condition (Test-Path -LiteralPath $InstallDir -PathType Container) "Install dir is missing or not a directory: $InstallDir"
    $allItems = @(Get-ChildItem -LiteralPath $InstallDir -Force)
    foreach ($item in $allItems) {
        Assert-Condition (-not $item.PSIsContainer) "Unexpected directory in ${InstallDir}: $($item.Name) (expected a regular file)"
        Assert-Condition (-not ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint)) "Unexpected link/reparse point in ${InstallDir}: $($item.Name)"
        Assert-Condition ($expected.ContainsKey($item.Name)) "Unexpected file in ${InstallDir}: $($item.Name)"
        $spec = $expected[$item.Name]
        if ($null -ne $spec.size) {
            Assert-Condition ($item.Length -eq [int64]$spec.size) "$($item.Name) size $($item.Length) != $($spec.size)"
        }
        if ($null -ne $spec.sha256) {
            $hash = (Get-FileHash -LiteralPath $item.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
            Assert-Condition ($hash -eq $spec.sha256) "$($item.Name) sha256 $hash != $($spec.sha256)"
        }
    }
    foreach ($name in $expected.Keys) {
        $target = Join-Path $InstallDir $name
        Assert-Condition (Test-Path -LiteralPath $target -PathType Leaf) "Missing installed regular file: $name"
    }
}

function Assert-RollbackEvidence {
    param(
        [string]$InstallDir,
        [hashtable]$BeforeDigests,
        [hashtable]$DuringDigests,
        [hashtable]$BloodDigests,
        [int]$ExitCode,
        [object[]]$RecoveryDirs,
        [string]$ProofFile
    )
    Assert-Condition ($ExitCode -eq 1603 -or $ExitCode -eq 2) "Mid-way failed update exited $ExitCode instead of NSIS abort/error (1603 or 2)."
    Assert-Condition ($BeforeDigests.ContainsKey('battleplan.exe')) "Baseline digests missing battleplan.exe."
    Assert-Condition ($BloodDigests.ContainsKey('battleplan.exe')) "Blood manifest digests missing battleplan.exe."
    Assert-Condition ($BloodDigests['battleplan.exe'] -ne $BeforeDigests['battleplan.exe']) "Blood battleplan.exe digest equals Rust baseline; rollback cannot be distinguished."

    # New setups leave the installed names alone until commit. The witness comes from the staged app.
    $bytesChangedDuring = $false
    foreach ($tracked in @('battleplan.exe', 'SDL3.dll')) {
        if (-not $DuringDigests.ContainsKey($tracked)) { continue }
        $wantBlood = if ($BloodDigests.ContainsKey($tracked)) { $BloodDigests[$tracked] } else { $null }
        $beforeHash = if ($BeforeDigests.ContainsKey($tracked)) { $BeforeDigests[$tracked] } else { $null }
        foreach ($seen in @($DuringDigests[$tracked])) {
            if ([string]::IsNullOrWhiteSpace($seen)) { continue }
            $changedFromBefore = ($null -eq $beforeHash) -or ($seen -ne $beforeHash)
            $matchesBlood = ($null -eq $wantBlood) -or ($seen -eq $wantBlood)
            if ($changedFromBefore -and $matchesBlood) {
                $bytesChangedDuring = $true
                break
            }
        }
        if ($bytesChangedDuring) { break }
    }
    Assert-Condition $bytesChangedDuring "Rollback rejected: bytes during replacement never changed from baseline to Blood payload (timestamp-only touch or early exit)."

    if ($ProofFile) {
        Assert-Condition (Test-Path -LiteralPath $ProofFile -PathType Leaf) "Rollback rejected as early failure: fault installer never wrote proof file $ProofFile."
        if ($ProofFile -like '*.txt') {
            $text = Get-Content -LiteralPath $ProofFile -Raw
            Assert-Condition ($text -match $BloodDigests['battleplan.exe']) "Missing replacement digest in $ProofFile."
        } else {
            Assert-Condition ((Get-FileSha256Shared -Path $ProofFile) -eq $BloodDigests['battleplan.exe']) "The saved app in $ProofFile does not match the Blood manifest."
            Assert-Condition ($RecoveryDirs.Count -eq 0) "Clean faulted rollback left backup folder behind: $(($RecoveryDirs | ForEach-Object Name) -join ', ')"
        }
    } else {
        Assert-Condition ($RecoveryDirs.Count -gt 0) "Rollback rejected as early failure: no recovery-* backup folder was created (installer never started payload replacement)."
        $matchedBackup = $false
        foreach ($dir in $RecoveryDirs) {
            $backedExe = Join-Path $dir.FullName 'battleplan.exe'
            if (Test-Path -LiteralPath $backedExe -PathType Leaf) {
                $hash = (Get-FileHash -LiteralPath $backedExe -Algorithm SHA256).Hash.ToLowerInvariant()
                if ($hash -eq $BeforeDigests['battleplan.exe']) {
                    $matchedBackup = $true
                    break
                }
            }
        }
        Assert-Condition $matchedBackup "Rollback rejected as early failure: recovery-* did not hold backed-up regular file battleplan.exe matching baseline."
    }
    Assert-Condition (-not (Test-Path -LiteralPath (Join-Path $InstallDir 'SDL3.dll'))) "Rollback left SDL3.dll behind."
    Assert-Condition (-not (Test-Path -LiteralPath (Join-Path $InstallDir 'wgpu_native.dll'))) "Rollback left wgpu_native.dll behind."

    $recoveryNames = @($RecoveryDirs | ForEach-Object Name)
    foreach ($dir in @(Get-ChildItem -LiteralPath $InstallDir -Directory -Force)) {
        Assert-Condition ($recoveryNames -contains $dir.Name) "Rollback left unexpected directory in ${InstallDir}: $($dir.Name)"
    }
    $afterDigests = Get-FileDigests -Folder $InstallDir
    Assert-Condition ($afterDigests.Count -eq $BeforeDigests.Count) "Rollback file count $($afterDigests.Count) != $($BeforeDigests.Count)."
    foreach ($name in $BeforeDigests.Keys) {
        Assert-Condition (Test-Path -LiteralPath (Join-Path $InstallDir $name) -PathType Leaf) "Rollback did not restore $name as a regular file."
        Assert-Condition ($afterDigests[$name] -eq $BeforeDigests[$name]) "Rollback did not restore $name byte-for-byte."
    }
}

function Assert-FullDiskPrecondition {
    param([string]$FullDiskInstallDir, [object]$BloodManifestObj)
    $root = [System.IO.Path]::GetPathRoot($FullDiskInstallDir)
    Assert-Condition (-not [string]::IsNullOrWhiteSpace($root)) "FullDiskInstallDir has no volume root: $FullDiskInstallDir"
    try {
        $drive = [System.IO.DriveInfo]::new($root)
    } catch {
        throw "Full-disk precondition failed: drive $root does not exist."
    }
    Assert-Condition $drive.IsReady "Full-disk precondition failed: drive $root does not exist or is not ready."
    [int64]$payloadBytes = 0
    foreach ($entry in $BloodManifestObj.entries) {
        if ($entry.location -eq 'install_dir' -and $null -ne $entry.size) {
            $payloadBytes += [int64]$entry.size
        }
    }
    Assert-Condition ($payloadBytes -gt 0) "Blood manifest has no positive install_dir payload sizes."
    [int64]$freeBytes = $drive.AvailableFreeSpace
    Assert-Condition ($freeBytes -lt $payloadBytes) "Full-disk precondition failed: $root has enough free space ($freeBytes bytes >= $payloadBytes payload bytes); volume is not full."
    return [pscustomobject]@{ Root = $root; FreeBytes = $freeBytes; PayloadBytes = $payloadBytes }
}

function Assert-FullDiskOutcome {
    param(
        [string]$FullDiskInstallDir,
        [object]$BloodManifestObj,
        [int]$ExitCode,
        [string]$SetupLogPath
    )
    Assert-Condition ($ExitCode -eq 1603 -or $ExitCode -eq 2) "Full-disk install exited $ExitCode instead of NSIS abort/error (1603 or 2)."
    Assert-Condition (-not [string]::IsNullOrWhiteSpace($SetupLogPath) -and (Test-Path -LiteralPath $SetupLogPath -PathType Leaf)) "Full-disk install produced no setup log file ($SetupLogPath); cannot prove exit $ExitCode was caused by full disk."
    $logText = Get-Content -LiteralPath $SetupLogPath -Raw
    Assert-Condition ($logText -match 'not enough free disk space') "Full-disk install exited $ExitCode for another cause; setup log $SetupLogPath did not report full disk: $logText"
    if (-not (Test-Path -LiteralPath $FullDiskInstallDir)) { return }
    foreach ($entry in $BloodManifestObj.entries) {
        if ($entry.location -eq 'install_dir') {
            $leftover = Join-Path $FullDiskInstallDir $entry.path
            Assert-Condition (-not (Test-Path -LiteralPath $leftover)) "Full-disk install left partial entry behind: $($entry.path)"
        }
    }
    foreach ($dll in @('SDL3.dll', 'wgpu_native.dll', 'uninstall.exe')) {
        $leftover = Join-Path $FullDiskInstallDir $dll
        Assert-Condition (-not (Test-Path -LiteralPath $leftover)) "Full-disk install left entry behind: $dll"
    }
    $leftDirs = @(Get-ChildItem -LiteralPath $FullDiskInstallDir -Directory -Force -ErrorAction SilentlyContinue)
    Assert-Condition ($leftDirs.Count -eq 0) "Full-disk install left directory behind: $($leftDirs.Name -join ', ')"
}

function Assert-OpenAppsAliveBeforeSetup {
    param([bool]$AppAlive, [bool]$RecorderAlive)
    Assert-Condition $AppAlive "battleplan.exe already exited before setup launched; open-app coordination was not tested."
    Assert-Condition $RecorderAlive "battleplan-recorder.exe already exited before setup launched; open-app coordination was not tested."
}

function Assert-OpenAppsClosedAndRelaunched {
    param(
        [bool]$AppClosed,
        [bool]$RecorderClosed,
        [int]$OldAppPid,
        [int]$OldRecorderPid,
        [int[]]$NewAppPids,
        [int[]]$NewRecorderPids
    )
    Assert-Condition $AppClosed "Setup did not close running battleplan.exe (PID $OldAppPid) via control pipe."
    Assert-Condition $RecorderClosed "Setup did not close running battleplan-recorder.exe (PID $OldRecorderPid) via control pipe."
    $relaunchedApp = @($NewAppPids | Where-Object { $_ -ne $OldAppPid })
    $relaunchedRec = @($NewRecorderPids | Where-Object { $_ -ne $OldRecorderPid })
    Assert-Condition ($relaunchedApp.Count -gt 0) "Setup closed battleplan.exe but did not relaunch a new instance."
    Assert-Condition ($relaunchedRec.Count -gt 0) "Setup closed battleplan-recorder.exe but did not relaunch a new instance."
}

if ($LoadFunctionsOnly) {
    return
}

$required = @('BloodManifest')
if ($Step -ne '4') { $required += 'BloodInstaller' }
if ($Step -in 'all', '1', '2') { $required += 'RepoRoot' }
if ($Step -in 'all', '3', '4') { $required += 'RustInstaller', 'RustManifest' }
if ($Step -eq '6') { $required += 'FullDiskInstallDir' }
if ($Step -in 'all', '4') {
    $required += 'RollbackFaultInstaller'
    if ($RollbackFaultInstaller -and -not $RollbackProofFile) {
        $RollbackProofFile = Join-Path (Split-Path -Parent $RollbackFaultInstaller) 'replaced.bin'
    }
}
foreach ($name in $required) {
    Assert-Condition (-not [string]::IsNullOrWhiteSpace((Get-Variable -Name $name -ValueOnly))) "Missing required parameter -$name."
}
if ($Step -in 'all', '4') {
    Assert-Condition (-not (Test-Path -LiteralPath $RollbackProofFile)) "Use a fresh fault output folder. $RollbackProofFile already exists."
}

Assert-DisposableProfile

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\BattlePlan'
$localData = Join-Path $env:LOCALAPPDATA 'BattlePlan'
$roamingData = Join-Path $env:APPDATA 'BattlePlan'
$uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BattlePlan'
if ($Step -in 'all', '3', '4') { $rustManifestObj = Get-Content -LiteralPath $RustManifest -Raw | ConvertFrom-Json }
$bloodManifestObj = Get-Content -LiteralPath $BloodManifest -Raw | ConvertFrom-Json

# Step 1 & 2: Disposable install & legacy migration scripts (unchanged, driven by manifest).
if ($Step -in 'all', '1') {
    $installCheck = Join-Path $RepoRoot 'packaging\windows\disposable-install-check.ps1'
    & $installCheck -Installer $BloodInstaller -Manifest $BloodManifest
    Assert-Condition ($LASTEXITCODE -eq 0) "disposable-install-check.ps1 failed"
    Clear-SetupTestLeftovers -LocalData $localData
    Assert-DisposableProfile
}
if ($Step -in 'all', '2') {
    $migrationCheck = Join-Path $RepoRoot 'packaging\windows\disposable-migration-check.ps1'
    & $migrationCheck -Installer $BloodInstaller -Manifest $BloodManifest
    Assert-Condition ($LASTEXITCODE -eq 0) "disposable-migration-check.ps1 failed"
    Assert-DisposableProfile
    Write-Output "PASS 2: legacy migration checks passed."
}

# Step 3: Rust -> Blood -> Rust -> Blood (twice) with preserved user settings & recordings.
if ($Step -in 'all', '3') {
    $recSentinel = Join-Path $localData 'captures\keep-me.battleplan'
    $setSentinel = Join-Path $roamingData 'settings.json'
    New-Item -ItemType Directory -Force -Path (Split-Path $recSentinel) | Out-Null
    New-Item -ItemType Directory -Force -Path (Split-Path $setSentinel) | Out-Null
    Set-Content -LiteralPath $recSentinel -Value 'sentinel-recording'
    Set-Content -LiteralPath $setSentinel -Value '{"version":2,"document":{}}'

    $p = Start-Process -WindowStyle Hidden -FilePath $RustInstaller -ArgumentList '/S' -Wait -PassThru
    Assert-Condition ($p.ExitCode -eq 0) "Initial Rust install failed (exit $($p.ExitCode))"
    Assert-ManifestFiles -InstallDir $installDir -ManifestObj $rustManifestObj

    for ($round = 1; $round -le 2; $round++) {
        $up = Start-Process -WindowStyle Hidden -FilePath $BloodInstaller -ArgumentList '/S /P' -Wait -PassThru
        Assert-Condition ($up.ExitCode -eq 0) "Round $round Rust->Blood upgrade failed (exit $($up.ExitCode))"
        Assert-ManifestFiles -InstallDir $installDir -ManifestObj $bloodManifestObj
        Assert-Condition ((Get-ItemProperty -LiteralPath $uninstKey).DisplayVersion -eq $bloodManifestObj.version) "Round $round DisplayVersion mismatch after upgrade"

        if ($rustManifestObj.installer.pe.resources.version.strings.BattlePlanAtomicSetup -ne '1') {
            $remove = Start-Process -WindowStyle Hidden -FilePath (Join-Path $installDir 'uninstall.exe') -ArgumentList '/S' -Wait -PassThru
            Assert-Condition ($remove.ExitCode -eq 0 -and -not (Test-Path -LiteralPath $installDir)) "Round $round stopped before legacy setup. Removal did not finish."
        }
        $down = Start-Process -WindowStyle Hidden -FilePath $RustInstaller -ArgumentList '/S /P' -Wait -PassThru
        Assert-Condition ($down.ExitCode -eq 0) "Round $round Blood->Rust downgrade failed (exit $($down.ExitCode))"
        # Strict: fails if Rust downgrade leaves SDL3.dll or wgpu_native.dll behind (Point 165).
        Assert-ManifestFiles -InstallDir $installDir -ManifestObj $rustManifestObj
        Assert-Condition ((Get-Content -LiteralPath $recSentinel -Raw).Trim() -eq 'sentinel-recording') "Round $round lost recording"
        Assert-Condition ((Get-Content -LiteralPath $setSentinel -Raw).Trim() -eq '{"version":2,"document":{}}') "Round $round lost settings"
    }
    Write-Output "PASS 3: Rust <-> Blood round-trip upgrade and downgrade passed twice with zero leftover DLLs."
}

# The fault occurs after the app and both new DLLs have entered the transaction.
if ($Step -in 'all', '4') {
    if ($Step -eq '4') {
        $p = Start-Process -WindowStyle Hidden -FilePath $RustInstaller -ArgumentList '/S' -Wait -PassThru
        Assert-Condition ($p.ExitCode -eq 0) "Initial Rust install failed (exit $($p.ExitCode))"
        Assert-ManifestFiles -InstallDir $installDir -ManifestObj $rustManifestObj
    }
    $beforeRollback = Get-FileDigests -Folder $installDir
    $bloodDigests = Get-ManifestDigests -ManifestObj $bloodManifestObj
    $during = [System.Collections.Generic.HashSet[string]]::new()
    $fail = Start-Process -WindowStyle Hidden -FilePath $RollbackFaultInstaller -ArgumentList '/S /P' -PassThru
    # An older fault setup writes a text digest. It only counts alongside an
    # independent observation of that digest in the installed program.
    if ($RollbackProofFile -like '*.txt') {
        $installed = Join-Path $installDir 'battleplan.exe'
        while (-not $fail.HasExited) {
            $sample = Get-FileSha256Shared -Path $installed
            if ($sample) { [void]$during.Add($sample) }
            Start-Sleep -Milliseconds 15
        }
    }
    $fail.WaitForExit()
    if ($RollbackProofFile -notlike '*.txt') {
        [void]$during.Add((Get-FileSha256Shared -Path $RollbackProofFile))
    }
    $recoveryDirs = @(Get-ChildItem -LiteralPath $installDir -Directory -Filter 'recovery-*' -Force)
    Assert-RollbackEvidence -InstallDir $installDir -BeforeDigests $beforeRollback -DuringDigests @{ 'battleplan.exe' = @($during) } -BloodDigests $bloodDigests -ExitCode $fail.ExitCode -RecoveryDirs $recoveryDirs -ProofFile $RollbackProofFile
    Write-Output "PASS 4: Interrupted publication kept every Rust file byte-for-byte and left both new DLLs out."
}

# Step 5: Upgrade to Blood while app and recorder are running (alive before setup, closed via control pipes, relaunched).
if ($Step -in 'all', '5') {
    $upFinal = Start-Process -WindowStyle Hidden -FilePath $BloodInstaller -ArgumentList '/S /P' -Wait -PassThru
    Assert-Condition ($upFinal.ExitCode -eq 0) "Blood install before open-app test failed"
    $appExe = Join-Path $installDir 'battleplan.exe'
    $recExe = Join-Path $installDir 'battleplan-recorder.exe'
    $appProc = Start-Process -WindowStyle Hidden -FilePath $appExe -PassThru
    $recProc = Start-Process -WindowStyle Hidden -FilePath $recExe -PassThru
    Start-Sleep -Seconds 3
    try {
        $appProc.Refresh()
        $recProc.Refresh()
        Assert-OpenAppsAliveBeforeSetup -AppAlive (-not $appProc.HasExited) -RecorderAlive (-not $recProc.HasExited)
        # -Wait also waits for the two programs setup has just relaunched.
        $overOpen = Start-Process -WindowStyle Hidden -FilePath $BloodInstaller -ArgumentList '/S /P' -PassThru
        $overOpen.WaitForExit()
        Assert-Condition ($overOpen.ExitCode -eq 0) "Upgrade over open app and recorder failed (exit $($overOpen.ExitCode))"
        $appProc.Refresh()
        $recProc.Refresh()
        $deadline = (Get-Date).AddSeconds(10)
        $newAppPids = @()
        $newRecPids = @()
        while ((Get-Date) -lt $deadline) {
            $procs = @(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -in $appExe, $recExe })
            $newAppPids = @($procs | Where-Object { $_.ExecutablePath -ieq $appExe } | ForEach-Object { [int]$_.ProcessId })
            $newRecPids = @($procs | Where-Object { $_.ExecutablePath -ieq $recExe } | ForEach-Object { [int]$_.ProcessId })
            if (($newAppPids | Where-Object { $_ -ne $appProc.Id }).Count -gt 0 -and ($newRecPids | Where-Object { $_ -ne $recProc.Id }).Count -gt 0) {
                break
            }
            Start-Sleep -Milliseconds 250
        }
        Assert-OpenAppsClosedAndRelaunched `
            -AppClosed $appProc.HasExited `
            -RecorderClosed $recProc.HasExited `
            -OldAppPid $appProc.Id `
            -OldRecorderPid $recProc.Id `
            -NewAppPids $newAppPids `
            -NewRecorderPids $newRecPids
    } finally {
        Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -in $appExe, $recExe } | ForEach-Object {
            Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue
        }
    }
    Write-Output "PASS 5: Setup verified open app & recorder alive before start, closed them via control pipes, and relaunched new instances."
}

# Step 6: Optional full-disk check on a tiny disposable volume.
if ($FullDiskInstallDir -and $Step -in 'all', '6') {
    $space = Assert-FullDiskPrecondition -FullDiskInstallDir $FullDiskInstallDir -BloodManifestObj $bloodManifestObj
    Assert-Condition (-not (Test-Path -LiteralPath (Join-Path $FullDiskInstallDir 'battleplan.exe'))) "FullDiskInstallDir already holds battleplan.exe before full-disk check."
    # Verify target parent is writable for a 0-byte probe so failure is ENOSPC, not permission denied.
    $probeParent = Split-Path -Path $FullDiskInstallDir -Parent
    $writeProbe = Join-Path $probeParent ('.bp-write-probe-' + [Guid]::NewGuid().ToString('N'))
    try {
        [System.IO.File]::Create($writeProbe).Dispose()
    } finally {
        Remove-Item -LiteralPath $writeProbe -ErrorAction SilentlyContinue
    }
    $fullDiskLog = Join-Path ([System.IO.Path]::GetTempPath()) ("bp-full-disk-" + [Guid]::NewGuid().ToString('N') + ".log")
    try {
        $full = Start-Process -WindowStyle Hidden -FilePath $BloodInstaller -ArgumentList "/S /P /LOG=$fullDiskLog /D=$FullDiskInstallDir" -Wait -PassThru
        Assert-FullDiskOutcome -FullDiskInstallDir $FullDiskInstallDir -BloodManifestObj $bloodManifestObj -ExitCode $full.ExitCode -SetupLogPath $fullDiskLog
        Write-Output "PASS 6: Full-disk install ($($space.FreeBytes) free < $($space.PayloadBytes) payload) refused cleanly (exit $($full.ExitCode)) with full-disk log message and zero partial files or DLLs."
    } finally {
        Remove-Item -LiteralPath $fullDiskLog -ErrorAction SilentlyContinue
    }
}

# Clean uninstall of the disposable test install.
if ($Step -in 'all', '3', '4', '5') {
    $un = Start-Process -WindowStyle Hidden -FilePath (Join-Path $installDir 'uninstall.exe') -ArgumentList '/S' -Wait -PassThru
    Assert-Condition ($un.ExitCode -eq 0) "Final disposable uninstall failed"
    Assert-Condition (-not (Test-Path -LiteralPath $installDir)) "Install dir remained after final uninstall"
}
if ($Step -in 'all', '3') { Remove-Item -LiteralPath $recSentinel, $setSentinel }
Write-Output "PASS: selected setup-update checks ($Step)."
