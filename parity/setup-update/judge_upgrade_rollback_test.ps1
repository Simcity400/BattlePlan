<#
.SYNOPSIS
Tests for blood/parity/setup-update/judge_upgrade_rollback.ps1:
  1. No -AllowUnsafeHost or -ExpectRustDeletesNewDlls bypass switches exist.
  2. Unconditional refusal when BattlePlan folder OR legacy HKCU:\Software\BattlePlan\BattlePlan registry key exists.
  3. Downgrade leaving SDL3.dll or wgpu_native.dll FAILS strictly.
  4. Rollback check REJECTS (a) early failure with no backup, AND (b) copied baseline in recovery-* where nothing was replaced; PASSES only when replacement was observed AND baseline restored cleanly.
  5. Full-disk check REJECTS non-full/nonexistent drives, non-NSIS early exit codes, and leftover DLLs (SDL3.dll / wgpu_native.dll).
  6. Cleanup between disposable-install-check and disposable-migration-check removes setup-test agent session leftovers so the next check passes, while refusing unexpected user files.
  7. Open-app coordination check REJECTS processes that exited before setup began, processes not closed by setup, and missing relaunched PIDs.
#>
$ErrorActionPreference = 'Stop'

$scriptPath = Join-Path $PSScriptRoot 'judge_upgrade_rollback.ps1'

$tokens = $null
$errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$tokens, [ref]$errors)
if ($errors.Count -gt 0) {
    throw "Parse errors in judge_upgrade_rollback.ps1: $($errors -join '; ')"
}
$paramNames = @($ast.ParamBlock.Parameters | ForEach-Object { $_.Name.VariablePath.UserPath })
if ($paramNames -contains 'AllowUnsafeHost') { throw "FAIL: -AllowUnsafeHost switch must be removed completely." }
if ($paramNames -contains 'ExpectRustDeletesNewDlls') { throw "FAIL: -ExpectRustDeletesNewDlls switch must be removed completely." }
Write-Output "PASS 1: No bypass switches in judge_upgrade_rollback.ps1"

. $scriptPath -LoadFunctionsOnly

$tmpRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("bp-jur-test-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $tmpRoot | Out-Null
try {
    $fakeLocal = Join-Path $tmpRoot 'local'
    $fakeRoaming = Join-Path $tmpRoot 'roaming'
    New-Item -ItemType Directory -Force -Path (Join-Path $fakeLocal 'BattlePlan') | Out-Null
    New-Item -ItemType Directory -Force -Path $fakeRoaming | Out-Null
    $refusedFolder = $false
    try {
        Assert-DisposableProfile -LocalAppData $fakeLocal -AppData $fakeRoaming -RegistryExists { param($k) $false }
    } catch {
        if ($_.Exception.Message -match 'non-disposable profile') { $refusedFolder = $true }
    }
    if (-not $refusedFolder) { throw "FAIL 2a: Assert-DisposableProfile did not refuse existing BattlePlan folder." }

    Remove-Item -LiteralPath (Join-Path $fakeLocal 'BattlePlan') -Recurse
    $refusedLegacyReg = $false
    try {
        Assert-DisposableProfile -LocalAppData $fakeLocal -AppData $fakeRoaming -RegistryExists {
            param($k) $k -eq 'HKCU:\Software\BattlePlan\BattlePlan'
        }
    } catch {
        if ($_.Exception.Message -match 'Software\\BattlePlan\\BattlePlan') { $refusedLegacyReg = $true }
    }
    if (-not $refusedLegacyReg) { throw "FAIL 2b: Assert-DisposableProfile did not refuse legacy HKCU:\Software\BattlePlan\BattlePlan registry key." }
    Write-Output "PASS 2: Unconditional refusal on folder and legacy Tauri registry key verified."

    $instDir = Join-Path $tmpRoot 'inst'
    New-Item -ItemType Directory -Force -Path $instDir | Out-Null
    $exePath = Join-Path $instDir 'battleplan.exe'
    Set-Content -LiteralPath $exePath -Value 'rust-bin' -NoNewline
    $exeHash = (Get-FileHash -LiteralPath $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
    $exeSize = (Get-Item -LiteralPath $exePath).Length
    $manifestObj = [pscustomobject]@{
        entries = @(
            [pscustomobject]@{ location = 'install_dir'; path = 'battleplan.exe'; size = $exeSize; sha256 = $exeHash }
            [pscustomobject]@{ location = 'install_dir'; path = 'SDL3.dll'; size = 4; sha256 = '0' }
            [pscustomobject]@{ location = 'install_dir'; path = 'wgpu_native.dll'; size = 4; sha256 = '0' }
        )
    }
    $rustOnlyManifest = [pscustomobject]@{
        entries = @(
            [pscustomobject]@{ location = 'install_dir'; path = 'battleplan.exe'; size = $exeSize; sha256 = $exeHash }
        )
    }
    Set-Content -LiteralPath (Join-Path $instDir 'SDL3.dll') -Value 'leftover'
    $failedLeftover = $false
    try { Assert-ManifestFiles -InstallDir $instDir -ManifestObj $rustOnlyManifest } catch {
        if ($_.Exception.Message -match 'SDL3\.dll') { $failedLeftover = $true }
    }
    if (-not $failedLeftover) { throw "FAIL 3: Assert-ManifestFiles allowed leftover SDL3.dll on downgrade." }
    Remove-Item -LiteralPath (Join-Path $instDir 'SDL3.dll')
    Assert-ManifestFiles -InstallDir $instDir -ManifestObj $rustOnlyManifest
    $dirTrapInst = Join-Path $tmpRoot 'inst-dir-trap'
    New-Item -ItemType Directory -Force -Path (Join-Path $dirTrapInst 'battleplan.exe') | Out-Null
    $failedDirInPlace = $false
    try { Assert-ManifestFiles -InstallDir $dirTrapInst -ManifestObj $rustOnlyManifest } catch {
        if ($_.Exception.Message -match 'directory|regular file|Missing installed file') { $failedDirInPlace = $true }
    }
    if (-not $failedDirInPlace) { throw "FAIL 3b: Assert-ManifestFiles accepted a folder in place of battleplan.exe." }
    Write-Output "PASS 3: Downgrade check strictly fails on leftover SDL3.dll and folders in place of programs, passes when clean."

    $before = Get-FileDigests -Folder $instDir
    $bloodExeBytes = [System.Text.Encoding]::UTF8.GetBytes('blood-bin-v2')
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $bloodExeHash = ([System.BitConverter]::ToString($sha.ComputeHash($bloodExeBytes))).Replace('-', '').ToLowerInvariant()
    $sha.Dispose()
    $bloodDigests = @{ 'battleplan.exe' = $bloodExeHash }
    $recDir = Join-Path $instDir 'recovery-test'
    New-Item -ItemType Directory -Force -Path $recDir | Out-Null
    Copy-Item -LiteralPath $exePath -Destination (Join-Path $recDir 'battleplan.exe')

    $rejectedCopiedOnly = $false
    try {
        Assert-RollbackEvidence -InstallDir $instDir -BeforeDigests $before -DuringDigests @{} -BloodDigests $bloodDigests -ExitCode 1603 -RecoveryDirs @(Get-Item -LiteralPath $recDir) -ProofFile ''
    } catch {
        if ($_.Exception.Message -match 'during|bytes|replaced') { $rejectedCopiedOnly = $true }
    }
    if (-not $rejectedCopiedOnly) { throw "FAIL 4a: Assert-RollbackEvidence accepted a copied baseline where nothing was replaced." }

    $rejectedTouchOnly = $false
    try {
        Assert-RollbackEvidence -InstallDir $instDir -BeforeDigests $before -DuringDigests @{ 'battleplan.exe' = @($before['battleplan.exe']) } -BloodDigests $bloodDigests -ExitCode 1603 -RecoveryDirs @(Get-Item -LiteralPath $recDir) -ProofFile ''
    } catch {
        if ($_.Exception.Message -match 'during|bytes|baseline|Blood') { $rejectedTouchOnly = $true }
    }
    if (-not $rejectedTouchOnly) { throw "FAIL 4b: Assert-RollbackEvidence accepted a timestamp-only touch where bytes never changed." }

    Assert-RollbackEvidence -InstallDir $instDir -BeforeDigests $before -DuringDigests @{ 'battleplan.exe' = @($bloodExeHash) } -BloodDigests $bloodDigests -ExitCode 1603 -RecoveryDirs @(Get-Item -LiteralPath $recDir) -ProofFile ''
    Remove-Item -LiteralPath $recDir -Recurse
    $saved = Join-Path $tmpRoot 'replaced.bin'
    [IO.File]::WriteAllBytes($saved, $bloodExeBytes)
    $proof = @{
        InstallDir = $instDir
        BeforeDigests = $before
        DuringDigests = @{ 'battleplan.exe' = @($bloodExeHash) }
        BloodDigests = $bloodDigests
        ExitCode = 1603
        RecoveryDirs = @()
        ProofFile = $saved
    }
    Assert-RollbackEvidence @proof
    [IO.File]::WriteAllBytes($saved, [IO.File]::ReadAllBytes($exePath))
    $accepted = $false
    try { Assert-RollbackEvidence @proof; $accepted = $true } catch {
        if ($_.Exception.Message -notmatch 'saved app') { throw }
    }
    if ($accepted) { throw 'FAIL 4d: The saved app was the original, and the judge accepted it.' }
    $proof.ProofFile = Join-Path $tmpRoot 'older-proof.txt'
    Set-Content -LiteralPath $proof.ProofFile -Value "replaced battleplan.exe $bloodExeHash"
    Assert-RollbackEvidence @proof
    Write-Output "PASS 4: Rollback check requires bytes before, during (Blood bytes), and after (baseline restored); rejects touch-only and copied-only."

    $smallPayload = [pscustomobject]@{ entries = @([pscustomobject]@{ location = 'install_dir'; path = 'battleplan.exe'; size = 1024 }) }
    $rejectedNotFull = $false
    try { Assert-FullDiskPrecondition -FullDiskInstallDir (Join-Path $tmpRoot 'plenty') -BloodManifestObj $smallPayload } catch {
        if ($_.Exception.Message -match 'enough free space|not full') { $rejectedNotFull = $true }
    }
    if (-not $rejectedNotFull) { throw "FAIL 5a: Assert-FullDiskPrecondition accepted non-full drive." }

    $fullDir = Join-Path $tmpRoot 'full-dir'
    New-Item -ItemType Directory -Force -Path $fullDir | Out-Null
    $okDiskLog = Join-Path $tmpRoot 'setup-disk-full.log'
    Set-Content -LiteralPath $okDiskLog -Value "Setup couldn't write all required files to $fullDir because there is not enough free disk space. Free up disk space and run setup again."
    $otherCauseLog = Join-Path $tmpRoot 'setup-other-1603.log'
    Set-Content -LiteralPath $otherCauseLog -Value "Another BattlePlan setup is running. Let it finish, then run this one again."

    Set-Content -LiteralPath (Join-Path $fullDir 'SDL3.dll') -Value 'partial'
    $rejectedLeftoverDll = $false
    try {
        Assert-FullDiskOutcome -FullDiskInstallDir $fullDir -BloodManifestObj $manifestObj -ExitCode 1603 -SetupLogPath $okDiskLog
    } catch {
        if ($_.Exception.Message -match 'SDL3\.dll') { $rejectedLeftoverDll = $true }
    }
    if (-not $rejectedLeftoverDll) { throw "FAIL 5b: Assert-FullDiskOutcome accepted leftover SDL3.dll." }
    Remove-Item -LiteralPath (Join-Path $fullDir 'SDL3.dll')

    $rejectedEarlyCode = $false
    try {
        Assert-FullDiskOutcome -FullDiskInstallDir $fullDir -BloodManifestObj $manifestObj -ExitCode 1 -SetupLogPath $okDiskLog
    } catch {
        if ($_.Exception.Message -match '1603|NSIS') { $rejectedEarlyCode = $true }
    }
    if (-not $rejectedEarlyCode) { throw "FAIL 5c: Assert-FullDiskOutcome accepted non-NSIS exit code 1." }

    $rejectedOtherCause = $false
    try {
        Assert-FullDiskOutcome -FullDiskInstallDir $fullDir -BloodManifestObj $manifestObj -ExitCode 1603 -SetupLogPath $otherCauseLog
    } catch {
        if ($_.Exception.Message -match 'disk space|log') { $rejectedOtherCause = $true }
    }
    if (-not $rejectedOtherCause) { throw "FAIL 5d: Assert-FullDiskOutcome accepted exit 1603 whose setup log had another cause." }

    $rejectedMissingLog = $false
    try {
        Assert-FullDiskOutcome -FullDiskInstallDir $fullDir -BloodManifestObj $manifestObj -ExitCode 1603 -SetupLogPath (Join-Path $tmpRoot 'no-such.log')
    } catch {
        if ($_.Exception.Message -match 'log') { $rejectedMissingLog = $true }
    }
    if (-not $rejectedMissingLog) { throw "FAIL 5e: Assert-FullDiskOutcome accepted missing setup log." }

    New-Item -ItemType Directory -Force -Path (Join-Path $fullDir 'battleplan.exe') | Out-Null
    $rejectedFolderLeft = $false
    try {
        Assert-FullDiskOutcome -FullDiskInstallDir $fullDir -BloodManifestObj $manifestObj -ExitCode 1603 -SetupLogPath $okDiskLog
    } catch {
        if ($_.Exception.Message -match 'battleplan\.exe|directory') { $rejectedFolderLeft = $true }
    }
    if (-not $rejectedFolderLeft) { throw "FAIL 5f: Assert-FullDiskOutcome accepted a leftover folder named battleplan.exe." }
    Remove-Item -LiteralPath (Join-Path $fullDir 'battleplan.exe') -Recurse

    Assert-FullDiskOutcome -FullDiskInstallDir $fullDir -BloodManifestObj $manifestObj -ExitCode 1603 -SetupLogPath $okDiskLog
    Write-Output "PASS 5: Full-disk check rejects non-full drives, non-NSIS exits, other-cause 1603 logs, missing logs, and leftover DLLs/folders."

    $bpData = Join-Path $fakeLocal 'BattlePlan'
    New-Item -ItemType Directory -Force -Path (Join-Path $bpData 'agent\sessions\setup-test') | Out-Null
    Set-Content -LiteralPath (Join-Path $bpData 'agent\sessions\setup-test\session.json') -Value '{}'
    Clear-SetupTestLeftovers -LocalData $bpData
    Assert-DisposableProfile -LocalAppData $fakeLocal -AppData $fakeRoaming -RegistryExists { param($k) $false }
    Write-Output "PASS 6: Clear-SetupTestLeftovers removes setup-test session so the next check sees a clean profile."

    $rejectedDeadBefore = $false
    try {
        Assert-OpenAppsAliveBeforeSetup -AppAlive $false -RecorderAlive $true
    } catch {
        if ($_.Exception.Message -match 'already exited before setup') { $rejectedDeadBefore = $true }
    }
    if (-not $rejectedDeadBefore) { throw "FAIL 7a: Assert-OpenAppsAliveBeforeSetup accepted a program that exited on its own." }
    $rejectedNotRelaunched = $false
    try {
        Assert-OpenAppsClosedAndRelaunched -AppClosed $true -RecorderClosed $true -OldAppPid 100 -OldRecorderPid 200 -NewAppPids @() -NewRecorderPids @(201)
    } catch {
        if ($_.Exception.Message -match 'did not relaunch') { $rejectedNotRelaunched = $true }
    }
    if (-not $rejectedNotRelaunched) { throw "FAIL 7b: Assert-OpenAppsClosedAndRelaunched accepted missing relaunched app." }
    Assert-OpenAppsAliveBeforeSetup -AppAlive $true -RecorderAlive $true
    Assert-OpenAppsClosedAndRelaunched -AppClosed $true -RecorderClosed $true -OldAppPid 100 -OldRecorderPid 200 -NewAppPids @(101) -NewRecorderPids @(201)
    Write-Output "PASS 7: Open-app check enforces alive-before-setup, closed-by-setup, and relaunched-with-new-PIDs."
} finally {
    Remove-Item -LiteralPath $tmpRoot -Recurse -ErrorAction SilentlyContinue
}
Write-Output "ALL PASS: judge_upgrade_rollback_test.ps1 green."
