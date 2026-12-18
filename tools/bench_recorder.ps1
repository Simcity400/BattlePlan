[CmdletBinding()]
param(
    [string]$Save = '',
    [string]$Scenario = '',
    [string]$Manifest = '',
    [ValidateSet('baseline', 'record')][string]$Mode = 'record',
    [int]$Seconds = 30,
    [int]$ThroughHour = 0,
    [int]$WarmupSeconds = 4,
    [ValidateRange(0, 4)][int]$Speed = 4,
    [string]$Tag = '',
    [string]$WorkRoot = '',
    [string]$GameExe = '',
    [string]$SourceUserDir = '',
    [string]$BinaryDirectory = '',
    [string[]]$Mod = @(),
    [string[]]$DisabledDlc = @(),
    [string]$DlcLoad = '',
    [switch]$Vanilla,
    [switch]$NoObserve,
    [switch]$StageOnly,
    [switch]$Force,
    [string]$RegisterScenario = '',
    [string]$WorkerSampler = '',
    [int]$ExistingPid = 0
)

$ErrorActionPreference = 'Stop'
$Mode = $Mode.ToLowerInvariant()
if (-not [Environment]::Is64BitProcess) {
    throw 'Run tools/bench_recorder.ps1 in 64-bit PowerShell.'
}

$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $WorkRoot) {
    if ($env:BATTLEPLAN_CAPTURES) {
        $WorkRoot = Join-Path $env:BATTLEPLAN_CAPTURES 'recorder_bench'
    } else {
        $WorkRoot = Join-Path ([IO.Path]::GetTempPath()) 'battleplan_bench'
    }
}
$WorkRoot = [IO.Path]::GetFullPath($WorkRoot)
if ($WorkRoot.Contains('-')) {
    throw "WorkRoot '$WorkRoot' contains a hyphen. HOI4 splits command-line values at hyphens; pass a hyphen-free -WorkRoot or set BATTLEPLAN_CAPTURES to a hyphen-free directory."
}
New-Item -ItemType Directory -Path $WorkRoot -Force | Out-Null

if (-not $Manifest) {
    $Manifest = Join-Path $WorkRoot 'scenarios.json'
}
if (-not $BinaryDirectory) {
    $BinaryDirectory = Join-Path $repoRoot 'target\release'
}
$recorderExe = Join-Path $BinaryDirectory 'battleplan-cli.exe'
$smokeScript = Join-Path $repoRoot 'tools\smoke.ps1'
$analyzeScript = Join-Path $repoRoot 'tools\bench_analyze.py'
$lockPath = Join-Path $env:TEMP 'claude\hoi4_game.lock'
$utf8NoBom = [Text.UTF8Encoding]::new($false)

function Resolve-GameExe([string]$Explicit) {
    if ($Explicit) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Leaf)) {
            throw "HOI4 executable not found at: $Explicit"
        }
        return (Resolve-Path -LiteralPath $Explicit).ProviderPath
    }
    foreach ($envDir in @($env:BATTLEPLAN_GAME_DIR)) {
        if ($envDir) {
            $candidate = Join-Path $envDir 'hoi4.exe'
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                return (Resolve-Path -LiteralPath $candidate).ProviderPath
            }
        }
    }
    $steamRoots = New-Object System.Collections.Generic.List[string]
    foreach ($regPath in @('HKCU:\Software\Valve\Steam', 'HKLM:\SOFTWARE\WOW6432Node\Valve\Steam', 'HKLM:\SOFTWARE\Valve\Steam')) {
        try {
            $props = Get-ItemProperty -Path $regPath -ErrorAction Stop
            foreach ($propName in @('SteamPath', 'InstallPath')) {
                if ($props.PSObject.Properties[$propName] -and $props.$propName) {
                    $steamRoots.Add([string]$props.$propName)
                }
            }
        } catch {}
    }
    $libraryRoots = New-Object System.Collections.Generic.List[string]
    foreach ($sr in ($steamRoots | Select-Object -Unique)) {
        $libraryRoots.Add($sr)
        $vdf = Join-Path $sr 'steamapps\libraryfolders.vdf'
        if (Test-Path -LiteralPath $vdf -PathType Leaf) {
            $content = [IO.File]::ReadAllText($vdf)
            foreach ($m in [regex]::Matches($content, '"path"\s+"([^"]+)"')) {
                $libraryRoots.Add(($m.Groups[1].Value -replace '\\\\', '\'))
            }
        }
    }
    foreach ($lib in ($libraryRoots | Select-Object -Unique)) {
        $candidate = Join-Path $lib 'steamapps\common\Hearts of Iron IV\hoi4.exe'
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            return (Resolve-Path -LiteralPath $candidate).ProviderPath
        }
    }
    throw 'Could not locate hoi4.exe. Pass -GameExe or set BATTLEPLAN_GAME_DIR.'
}

function Resolve-SourceUserDir([string]$Explicit) {
    if ($Explicit) {
        if (-not (Test-Path -LiteralPath $Explicit -PathType Container)) {
            throw "Source Paradox user directory not found: $Explicit"
        }
        return (Resolve-Path -LiteralPath $Explicit).ProviderPath
    }
    $candidates = New-Object System.Collections.Generic.List[string]
    if ($env:BATTLEPLAN_USER_DIR) { $candidates.Add($env:BATTLEPLAN_USER_DIR) }
    $myDocs = [Environment]::GetFolderPath('MyDocuments')
    if ($myDocs) {
        $candidates.Add((Join-Path $myDocs 'Paradox Interactive\Hearts of Iron IV'))
    }
    if ($env:USERPROFILE) {
        $candidates.Add((Join-Path $env:USERPROFILE 'Documents\Paradox Interactive\Hearts of Iron IV'))
        $candidates.Add((Join-Path $env:USERPROFILE 'OneDrive\Documents\Paradox Interactive\Hearts of Iron IV'))
    }
    foreach ($c in ($candidates | Select-Object -Unique)) {
        if ($c -and (Test-Path -LiteralPath $c -PathType Container)) {
            return (Resolve-Path -LiteralPath $c).ProviderPath
        }
    }
    return ''
}

function Read-ModDescriptorName([string]$Path) {
    $text = [IO.File]::ReadAllText($Path)
    $m = [regex]::Match($text, '(?m)^\s*name\s*=\s*"([^"]+)"')
    if ($m.Success) { return $m.Groups[1].Value }
    return ''
}

function Format-ContinueGameDate([DateTime]$LocalTime) {
    $ci = [Globalization.CultureInfo]::InvariantCulture
    $dow = $LocalTime.ToString('ddd', $ci)
    $mon = $LocalTime.ToString('MMM', $ci)
    $day = $LocalTime.Day.ToString($ci).PadLeft(2, ' ')
    $hms = $LocalTime.ToString('HH:mm:ss', $ci)
    $yr = $LocalTime.ToString('yyyy', $ci)
    return "$dow $mon $day $hms $yr`n"
}

function Get-ShortHash([string]$Text) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $bytes = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($Text))
        return ([BitConverter]::ToString($bytes) -replace '-', '').ToLowerInvariant().Substring(0, 12)
    } finally {
        $sha.Dispose()
    }
}

function Resolve-ScenarioEntry([string]$Name, [string]$ManifestPath) {
    if (-not (Test-Path -LiteralPath $ManifestPath -PathType Leaf)) {
        throw "Scenario manifest not found at $ManifestPath. Pass -Save <path.hoi4> or register scenarios with -RegisterScenario."
    }
    $raw = [IO.File]::ReadAllText($ManifestPath) | ConvertFrom-Json
    if (-not $raw.PSObject.Properties['scenarios'] -or -not $raw.scenarios.PSObject.Properties[$Name]) {
        throw "Scenario '$Name' not found in $ManifestPath."
    }
    return $raw.scenarios.$Name
}

function Save-ScenarioEntry([string]$Name, [string]$ManifestPath, [string]$SavePath, [string]$SaveSha, [string[]]$Mods, [string[]]$DisabledDlcs) {
    $root = if (Test-Path -LiteralPath $ManifestPath -PathType Leaf) {
        [IO.File]::ReadAllText($ManifestPath) | ConvertFrom-Json
    } else {
        [pscustomobject]@{ scenarios = [pscustomobject]@{} }
    }
    if (-not $root.PSObject.Properties['scenarios']) {
        $root | Add-Member -NotePropertyName scenarios -NotePropertyValue ([pscustomobject]@{})
    }
    $entry = [ordered]@{
        save = $SavePath
        save_sha256 = $SaveSha
        mods = @($Mods)
        disabled_dlcs = @($DisabledDlcs)
    }
    if ($root.scenarios.PSObject.Properties[$Name]) {
        $root.scenarios.$Name = $entry
    } else {
        $root.scenarios | Add-Member -NotePropertyName $Name -NotePropertyValue $entry
    }
    $parent = Split-Path -Parent $ManifestPath
    New-Item -ItemType Directory -Path $parent -Force | Out-Null
    [IO.File]::WriteAllText($ManifestPath, ($root | ConvertTo-Json -Depth 6), $utf8NoBom)
}

if ($Scenario -and -not $Save) {
    $entry = Resolve-ScenarioEntry $Scenario $Manifest
    $Save = [string]$entry.save
    if ($Mod.Count -eq 0 -and $entry.PSObject.Properties['mods'] -and $entry.mods) {
        $Mod = @($entry.mods | ForEach-Object { [string]$_ })
    }
    if ($DisabledDlc.Count -eq 0 -and $entry.PSObject.Properties['disabled_dlcs'] -and $entry.disabled_dlcs) {
        $DisabledDlc = @($entry.disabled_dlcs | ForEach-Object { [string]$_ })
    }
}

if (-not $Save) {
    throw 'Pass -Save <path\to\save.hoi4> or -Scenario <name>.'
}
if (-not (Test-Path -LiteralPath $Save -PathType Leaf)) {
    throw "Save file not found: $Save"
}
$resolvedSave = (Resolve-Path -LiteralPath $Save).ProviderPath
$saveFileName = [IO.Path]::GetFileName($resolvedSave)
$saveStem = ([IO.Path]::GetFileNameWithoutExtension($resolvedSave) -replace '[^A-Za-z0-9._-]', '_')
$saveSha = (Get-FileHash -LiteralPath $resolvedSave -Algorithm SHA256).Hash.ToLowerInvariant()
$resolvedSourceUserDir = Resolve-SourceUserDir $SourceUserDir

$requestedMods = New-Object System.Collections.Generic.List[string]
$requestedDisabledDlcs = New-Object System.Collections.Generic.List[string]
foreach ($d in $DisabledDlc) {
    if ($d) { $requestedDisabledDlcs.Add($d) }
}

if ($DlcLoad) {
    if (-not (Test-Path -LiteralPath $DlcLoad -PathType Leaf)) {
        throw "dlc_load.json not found at: $DlcLoad"
    }
    $dlcJson = [IO.File]::ReadAllText($DlcLoad) | ConvertFrom-Json
    if ($dlcJson.PSObject.Properties['enabled_mods'] -and $dlcJson.enabled_mods) {
        foreach ($m in $dlcJson.enabled_mods) { $requestedMods.Add([string]$m) }
    }
    if ($dlcJson.PSObject.Properties['disabled_dlcs'] -and $dlcJson.disabled_dlcs) {
        foreach ($d in $dlcJson.disabled_dlcs) { $requestedDisabledDlcs.Add([string]$d) }
    }
}

foreach ($m in $Mod) {
    if ($m) { $requestedMods.Add($m) }
}

if (-not $Vanilla -and -not $DlcLoad -and $requestedMods.Count -eq 0) {
    $modProbeRaw = & python $analyzeScript --read-save-mods $resolvedSave
    if ($LASTEXITCODE -eq 0) {
        $modProbe = ($modProbeRaw | Out-String) | ConvertFrom-Json
        if ($modProbe.format -eq 'text' -and $modProbe.mods) {
            foreach ($modName in $modProbe.mods) {
                $requestedMods.Add([string]$modName)
            }
        } elseif ($modProbe.format -eq 'binary') {
            Write-Host "Note: '$saveFileName' is a binary save; running vanilla unless -Mod or -DlcLoad is specified."
        }
    }
}

$sourceModDir = if ($resolvedSourceUserDir) { Join-Path $resolvedSourceUserDir 'mod' } else { '' }
$sourceDescriptorsByName = @{}
if ($sourceModDir -and (Test-Path -LiteralPath $sourceModDir -PathType Container)) {
    foreach ($f in Get-ChildItem -LiteralPath $sourceModDir -Filter '*.mod' -File -ErrorAction SilentlyContinue) {
        $displayName = Read-ModDescriptorName $f.FullName
        if ($displayName -and -not $sourceDescriptorsByName.ContainsKey($displayName)) {
            $sourceDescriptorsByName[$displayName] = $f.FullName
        }
    }
}

$resolvedModDescriptors = New-Object System.Collections.Generic.List[object]
$seenModPaths = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$usedStagedLeaves = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
foreach ($spec in $requestedMods) {
    $descriptorPath = ''
    if (Test-Path -LiteralPath $spec -PathType Leaf) {
        $descriptorPath = (Resolve-Path -LiteralPath $spec).ProviderPath
    } elseif ($sourceModDir) {
        $rel = $spec -replace '^mod[\\/]', ''
        $direct = Join-Path $sourceModDir $rel
        if (Test-Path -LiteralPath $direct -PathType Leaf) {
            $descriptorPath = (Resolve-Path -LiteralPath $direct).ProviderPath
        } elseif ($sourceDescriptorsByName.ContainsKey($spec)) {
            $descriptorPath = $sourceDescriptorsByName[$spec]
        }
    }
    if (-not $descriptorPath) {
        throw "Required mod descriptor '$spec' could not be resolved. Pass the .mod file path or set -SourceUserDir."
    }
    if (-not $seenModPaths.Add($descriptorPath)) { continue }
    $leaf = [IO.Path]::GetFileName($descriptorPath)
    if (-not $usedStagedLeaves.Add($leaf)) {
        $baseLeaf = [IO.Path]::GetFileNameWithoutExtension($leaf)
        $extLeaf = [IO.Path]::GetExtension($leaf)
        $leaf = "${baseLeaf}_$(Get-ShortHash $descriptorPath 8)${extLeaf}"
        $null = $usedStagedLeaves.Add($leaf)
    }
    $resolvedModDescriptors.Add([pscustomobject]@{
        SourcePath = $descriptorPath
        RelativeId = "mod/$leaf"
        Leaf = $leaf
    })
}

$enabledModIds = @($resolvedModDescriptors | ForEach-Object { $_.RelativeId })
$disabledDlcIds = @($requestedDisabledDlcs | Sort-Object -Unique)
$profileFingerprint = Get-ShortHash ("$saveSha|" + ($enabledModIds -join ',') + '|' + ($disabledDlcIds -join ','))
$profileStem = $saveStem -replace '-', '_'
$profileDir = Join-Path (Join-Path $WorkRoot 'profiles') "${profileStem}_${profileFingerprint}"
if ($profileDir.Contains('-')) {
    throw "Isolated profile path '$profileDir' contains a hyphen. HOI4 splits command-line values at hyphens."
}
$profileSavesDir = Join-Path $profileDir 'save games'
$profileModDir = Join-Path $profileDir 'mod'

if (-not ('BenchWin32Native' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class BenchWin32Native {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool CreateDirectoryW(string lpPathName, IntPtr lpSecurityAttributes);

    [DllImport("shell32.dll", SetLastError = true)]
    private static extern IntPtr CommandLineToArgvW([MarshalAs(UnmanagedType.LPWStr)] string lpCmdLine, out int pNumArgs);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr LocalFree(IntPtr hMem);

    public static bool TryAcquireDirectoryLock(string path, out int lastError) {
        if (CreateDirectoryW(path, IntPtr.Zero)) {
            lastError = 0;
            return true;
        }
        lastError = Marshal.GetLastWin32Error();
        return false;
    }

    public static string[] SplitCommandLine(string cmdLine) {
        if (string.IsNullOrEmpty(cmdLine)) return new string[0];
        int count = 0;
        IntPtr argv = CommandLineToArgvW(cmdLine, out count);
        if (argv == IntPtr.Zero) return new string[0];
        try {
            string[] result = new string[count];
            for (int i = 0; i < count; i++) {
                IntPtr ptr = Marshal.ReadIntPtr(argv, i * IntPtr.Size);
                result[i] = Marshal.PtrToStringUni(ptr) ?? "";
            }
            return result;
        } finally {
            LocalFree(argv);
        }
    }
}
'@
}

$lockParent = Split-Path -Parent $lockPath
New-Item -ItemType Directory -Path $lockParent -Force | Out-Null
$lockErr = 0
if (-not [BenchWin32Native]::TryAcquireDirectoryLock($lockPath, [ref]$lockErr)) {
    if ($lockErr -eq 183) {
        throw "Shared game lock is held: $lockPath"
    }
    throw "Failed to acquire shared game lock '$lockPath' (Win32 error $lockErr)."
}
$lockOwnerToken = 'bench-recorder-' + [Guid]::NewGuid().ToString()
$lockHeld = $false
try {
    [IO.File]::WriteAllText((Join-Path $lockPath 'owner'), $lockOwnerToken, $utf8NoBom)
    $lockHeld = $true
} catch {
    Remove-Item -LiteralPath $lockPath -Recurse -Force -ErrorAction SilentlyContinue
    throw
}

$gamePid = 0
$recProc = $null
$clockReader = $null

try {
New-Item -ItemType Directory -Path $profileSavesDir -Force | Out-Null
New-Item -ItemType Directory -Path $profileModDir -Force | Out-Null

if ($resolvedSourceUserDir) {
    foreach ($cfg in @('settings.txt', 'pdx_settings.txt')) {
        $srcCfg = Join-Path $resolvedSourceUserDir $cfg
        $dstCfg = Join-Path $profileDir $cfg
        if ((Test-Path -LiteralPath $srcCfg -PathType Leaf) -and -not (Test-Path -LiteralPath $dstCfg -PathType Leaf)) {
            Copy-Item -LiteralPath $srcCfg -Destination $dstCfg -Force
        }
    }
}

foreach ($existingMod in Get-ChildItem -LiteralPath $profileModDir -Filter '*.mod' -File -ErrorAction SilentlyContinue) {
    Remove-Item -LiteralPath $existingMod.FullName -Force
}
foreach ($desc in $resolvedModDescriptors) {
    $dstDesc = Join-Path $profileModDir $desc.Leaf
    $descText = [IO.File]::ReadAllText($desc.SourcePath)
    if ($resolvedSourceUserDir) {
        $descText = [regex]::Replace($descText, '(?m)^(\s*path\s*=\s*")([^"]+)(")', {
            param($match)
            $rawPath = $match.Groups[2].Value
            if ([IO.Path]::IsPathRooted($rawPath) -or $rawPath -match '^[A-Za-z]:[\\/]') {
                return $match.Value
            }
            $absPath = (Join-Path $resolvedSourceUserDir ($rawPath -replace '/', '\')) -replace '\\', '/'
            return $match.Groups[1].Value + $absPath + $match.Groups[3].Value
        })
    }
    [IO.File]::WriteAllText($dstDesc, $descText, $utf8NoBom)
}

$dlcLoadPayload = [ordered]@{
    enabled_mods = @($enabledModIds)
    disabled_dlcs = @($disabledDlcIds)
} | ConvertTo-Json -Depth 4
[IO.File]::WriteAllText((Join-Path $profileDir 'dlc_load.json'), $dlcLoadPayload, $utf8NoBom)

foreach ($existingSave in Get-ChildItem -LiteralPath $profileSavesDir -Filter '*.hoi4' -File -ErrorAction SilentlyContinue) {
    if ($existingSave.Name -ine $saveFileName) {
        Remove-Item -LiteralPath $existingSave.FullName -Force
    }
}
$stagedSavePath = Join-Path $profileSavesDir $saveFileName
$needCopy = $true
if (Test-Path -LiteralPath $stagedSavePath -PathType Leaf) {
    $srcLen = (Get-Item -LiteralPath $resolvedSave).Length
    $dstLen = (Get-Item -LiteralPath $stagedSavePath).Length
    if ($srcLen -eq $dstLen) {
        $dstSha = (Get-FileHash -LiteralPath $stagedSavePath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($dstSha -eq $saveSha) { $needCopy = $false }
    }
}
if ($needCopy) {
    Copy-Item -LiteralPath $resolvedSave -Destination $stagedSavePath -Force
}

$stagedSaveItem = Get-Item -LiteralPath $stagedSavePath
$continuePayload = [ordered]@{
    filename = $saveFileName
    title = $saveFileName
    desc = ''
    date = (Format-ContinueGameDate $stagedSaveItem.LastWriteTime)
    is_remote = $false
} | ConvertTo-Json -Depth 3
[IO.File]::WriteAllText((Join-Path $profileDir 'continue_game.json'), $continuePayload, $utf8NoBom)

if ($RegisterScenario) {
    $registeredModSources = @($resolvedModDescriptors | ForEach-Object { $_.SourcePath })
    Save-ScenarioEntry $RegisterScenario $Manifest $resolvedSave $saveSha $registeredModSources $disabledDlcIds
}

if ($StageOnly) {
    [ordered]@{
        staged = $true
        save = $saveFileName
        save_source = $resolvedSave
        save_sha256 = $saveSha
        profile_dir = $profileDir
        enabled_mods = @($enabledModIds)
        disabled_dlcs = @($disabledDlcIds)
        manifest = if ($RegisterScenario) { $Manifest } else { $null }
    } | ConvertTo-Json -Depth 4
    return
}

$resolvedGameExe = Resolve-GameExe $GameExe
if (-not (Test-Path -LiteralPath $recorderExe -PathType Leaf)) {
    throw "battleplan-cli.exe not found at $recorderExe. Build release binaries first: python tools/cargo.py build --release -p app-shell -p battleplan-cli -p collector"
}

$scenarioLabel = if ($Scenario) { $Scenario } else { $saveStem }
if (-not $Tag) {
    $Tag = "${scenarioLabel}_${Mode}_$(Get-Date -Format 'yyyyMMdd_HHmmss')"
}
if ($Tag -eq '.' -or $Tag -eq '..' -or $Tag -notmatch '^[A-Za-z0-9_.-]+$') {
    throw "Invalid -Tag '$Tag': must be a single directory name matching ^[A-Za-z0-9_.-]+$."
}
$runsRoot = [IO.Path]::GetFullPath((Join-Path $WorkRoot 'runs'))
$runDir = [IO.Path]::GetFullPath((Join-Path $runsRoot $Tag))
if ([IO.Path]::GetFullPath((Split-Path -Parent $runDir)) -ine $runsRoot) {
    throw "Refusing run directory outside '$runsRoot': $runDir"
}
$cacheDir = Join-Path $WorkRoot 'cache'
if (Test-Path -LiteralPath $runDir) {
    if (-not $Force) {
        throw "Run directory already exists: $runDir. Pass a unique -Tag or -Force."
    }
    $runItem = Get-Item -LiteralPath $runDir -Force
    if (-not $runItem.PSIsContainer) {
        throw "Refusing -Force deletion of non-directory path: $runDir"
    }
    for ($entry = $runItem; $null -ne $entry; $entry = $entry.Parent) {
        if ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Refusing -Force deletion through junction or symbolic link: $($entry.FullName)"
        }
    }
    $nestedReparse = Get-ChildItem -LiteralPath $runDir -Recurse -Force -ErrorAction Stop |
        Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } |
        Select-Object -First 1
    if ($nestedReparse) {
        throw "Refusing -Force recursive deletion containing junction or symbolic link: $($nestedReparse.FullName)"
    }
    Remove-Item -LiteralPath $runDir -Recurse -Force
}
New-Item -ItemType Directory -Path $runDir -Force | Out-Null
New-Item -ItemType Directory -Path $cacheDir -Force | Out-Null

if (-not ('BenchSysCpuTimes' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class BenchSysCpuTimes {
    [StructLayout(LayoutKind.Sequential)]
    public struct FILETIME { public uint Low; public uint High; }
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool GetSystemTimes(out FILETIME idle, out FILETIME kernel, out FILETIME user);
    static ulong ToU64(FILETIME ft) { return ((ulong)ft.High << 32) | ft.Low; }
    public static ulong[] Read() {
        FILETIME i, k, u;
        if (!GetSystemTimes(out i, out k, out u)) throw new InvalidOperationException("GetSystemTimes failed");
        return new ulong[] { ToU64(i), ToU64(k), ToU64(u) };
    }
}

public static class BenchHoi4Win {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
    delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hWnd, uint msg, UIntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] static extern uint MapVirtualKeyW(uint code, uint mapType);

    public static IntPtr FindGameWindow(uint targetPid, out string info) {
        IntPtr best = IntPtr.Zero;
        long bestArea = 0;
        string bestInfo = "";
        EnumWindows((hWnd, lp) => {
            uint pid;
            GetWindowThreadProcessId(hWnd, out pid);
            if (pid != targetPid || !IsWindowVisible(hWnd)) return true;
            RECT r;
            if (!GetWindowRect(hWnd, out r)) return true;
            long w = r.Right - r.Left;
            long h = r.Bottom - r.Top;
            long area = w * h;
            if (area > bestArea && w >= 640 && h >= 480) {
                bestArea = area;
                best = hWnd;
                var sb = new StringBuilder(256);
                GetWindowTextW(hWnd, sb, 256);
                bestInfo = string.Format("hwnd=0x{0:X} title='{1}' rect=({2},{3})-({4},{5}) {6}x{7}",
                    hWnd.ToInt64(), sb.ToString(), r.Left, r.Top, r.Right, r.Bottom, w, h);
            }
            return true;
        }, IntPtr.Zero);
        info = bestInfo;
        return best;
    }

    public static void PostKey(IntPtr hWnd, ushort vk) {
        uint scan = MapVirtualKeyW(vk, 0);
        long down = 1 | ((long)(scan & 0xFF) << 16);
        long up = down | (1L << 30) | (1L << 31);
        PostMessageW(hWnd, 0x0100, (UIntPtr)vk, (IntPtr)down);
        System.Threading.Thread.Sleep(60);
        PostMessageW(hWnd, 0x0101, (UIntPtr)vk, (IntPtr)up);
    }

    public static void PostConsole(IntPtr hWnd, string text) {
        PostKey(hWnd, 0xC0);
        System.Threading.Thread.Sleep(250);
        foreach (char c in text) {
            PostMessageW(hWnd, 0x0102, (UIntPtr)c, (IntPtr)1);
            System.Threading.Thread.Sleep(20);
        }
        System.Threading.Thread.Sleep(100);
        PostKey(hWnd, 0x0D);
        System.Threading.Thread.Sleep(250);
        PostKey(hWnd, 0xC0);
        System.Threading.Thread.Sleep(200);
    }
}
'@
}

. (Join-Path $repoRoot 'tools\game-clock.ps1')

function Get-ProcCpuSeconds([int]$ProcessId) {
    try {
        $p = Get-Process -Id $ProcessId -ErrorAction Stop
        $p.Refresh()
        return @{
            CpuSec = $p.TotalProcessorTime.TotalSeconds
            UserSec = $p.UserProcessorTime.TotalSeconds
            KernelSec = $p.PrivilegedProcessorTime.TotalSeconds
            WsMb = [math]::Round($p.WorkingSet64 / 1MB, 2)
            PeakWsMb = [math]::Round($p.PeakWorkingSet64 / 1MB, 2)
            PrivateMb = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)
        }
    } catch {
        return $null
    }
}

function Find-StatusJson([string]$OutDir) {
    $sessions = Join-Path $OutDir 'sessions'
    if (-not (Test-Path -LiteralPath $sessions)) { return $null }
    $found = Get-ChildItem -LiteralPath $sessions -Filter 'status.json' -Recurse -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1
    if ($found) { return $found.FullName }
    return $null
}

function Read-JsonSafe([string]$Path) {
    for ($i = 0; $i -lt 20; $i++) {
        try {
            $raw = [IO.File]::ReadAllText($Path)
            return ($raw | ConvertFrom-Json)
        } catch {
            Start-Sleep -Milliseconds 50
        }
    }
    return $null
}

    if ($ExistingPid -gt 0) {
        $procInfo = Get-CimInstance Win32_Process -Filter "ProcessId=$ExistingPid" -ErrorAction SilentlyContinue
        if (-not $procInfo) {
            throw "ExistingPid $ExistingPid is not running."
        }
        $cmdLine = [string]$procInfo.CommandLine
        $argv = [BenchWin32Native]::SplitCommandLine($cmdLine)
        $expectedProfileNorm = [IO.Path]::GetFullPath($profileDir).TrimEnd('\')
        $userDirArgs = New-Object System.Collections.Generic.List[string]
        foreach ($arg in $argv) {
            if ($arg -match '^(?i)-userdir(?:=(.*))?$') {
                $val = if ($null -ne $Matches[1]) { $Matches[1].Trim('"') } else { '' }
                $userDirArgs.Add($val)
            }
        }
        $matchedUserDir = $false
        if ($userDirArgs.Count -eq 1) {
            $argPath = $userDirArgs[0]
            if ([IO.Path]::IsPathRooted($argPath) -and ($argPath -match '^[A-Za-z]:[\\/]')) {
                try {
                    if ([IO.Path]::GetFullPath($argPath).TrimEnd('\') -ieq $expectedProfileNorm) {
                        $matchedUserDir = $true
                    }
                } catch {}
            }
        }
        if ($procInfo.Name -ine 'hoi4.exe' -or -not $matchedUserDir) {
            throw "Refusing -ExistingPid ${ExistingPid}: process must be hoi4.exe launched with one unambiguous rooted '-userdir=$expectedProfileNorm' (saw name='$($procInfo.Name)', cmd='$cmdLine')."
        }
        $gamePid = $ExistingPid
        Write-Host "[$Tag] Reusing verified isolated HOI4 PID=$gamePid..."
    } else {
        Write-Host "[$Tag] Launching $scenarioLabel ($saveFileName) in isolated profile $profileDir..."
        $launchOut = & powershell -NoProfile -File $smokeScript `
            -Action Launch `
            -GameExe $resolvedGameExe `
            -UserDirectory $profileDir `
            -ContinueLastSave `
            -ExpectedSave $saveFileName `
            -Out $runDir `
            -CaptureRoot $runsRoot `
            -BinaryDirectory $BinaryDirectory 2>&1

        $launchText = ($launchOut | Out-String)
        if ($launchText -match 'GameId\s*:\s*(\d+)') {
            $gamePid = [int]$Matches[1]
        } else {
            throw "Launch did not return GameId. Output: $launchText"
        }
        Write-Host "[$Tag] Launched HOI4 PID=$gamePid"
    }

    $clockReader = Open-GameClock $gamePid $recorderExe $runDir
    $loadDeadline = [DateTime]::UtcNow.AddSeconds(240)
    $clk = $null
    while ([DateTime]::UtcNow -lt $loadDeadline) {
        $clk = $clockReader.Sample()
        if ($clk -and $clk.presentation_valid -and $clk.hour -gt 0) { break }
        Start-Sleep -Milliseconds 500
    }
    if (-not $clk -or -not $clk.presentation_valid) {
        throw 'Game did not reach presentation_valid within 240s.'
    }
    Write-Host "[$Tag] Map ready: hour=$($clk.hour) speed=$($clk.speed) paused=$($clk.paused). Finding game window..."
    Start-Sleep -Seconds 2
    $winInfo = ''
    $gameHwnd = [BenchHoi4Win]::FindGameWindow([uint32]$gamePid, [ref]$winInfo)
    if ($gameHwnd -eq [IntPtr]::Zero) {
        throw "Could not find visible >=640x480 game window for PID $gamePid."
    }
    Write-Host "[$Tag] Found game window: $winInfo"

    if (-not $NoObserve) {
        [BenchHoi4Win]::PostConsole($gameHwnd, 'observe')
        Start-Sleep -Milliseconds 600
    }

    $clk = $clockReader.Sample()
    for ($i = 0; $i -lt 5 -and $clk.speed -lt $Speed; $i++) {
        [BenchHoi4Win]::PostKey($gameHwnd, 0x6B)
        Start-Sleep -Milliseconds 300
        $clk = $clockReader.Sample()
    }
    for ($i = 0; $i -lt 5 -and $clk.speed -gt $Speed; $i++) {
        [BenchHoi4Win]::PostKey($gameHwnd, 0x6D)
        Start-Sleep -Milliseconds 300
        $clk = $clockReader.Sample()
    }

    $recOutDir = Join-Path $runDir 'rec_out'
    $statusPath = $null
    if ($Mode -eq 'record') {
        New-Item -ItemType Directory -Path $recOutDir -Force | Out-Null
        $psi = New-Object Diagnostics.ProcessStartInfo
        $psi.FileName = $recorderExe
        $psi.Arguments = "dev record --once --confirm --out `"$recOutDir`" --user-dir `"$profileDir`" --cache-dir `"$cacheDir`""
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        if ($WorkerSampler) {
            $psi.EnvironmentVariables['BATTLEPLAN_WORKER_SAMPLER'] = $WorkerSampler
        }
        $recProc = [Diagnostics.Process]::Start($psi)
        $recOutTask = $recProc.StandardOutput.ReadToEndAsync()
        $recErrTask = $recProc.StandardError.ReadToEndAsync()
        Write-Host "[$Tag] Started battleplan-cli.exe dev record PID=$($recProc.Id), waiting for attach..."

        $attachDeadline = [DateTime]::UtcNow.AddSeconds(120)
        $attached = $false
        while ([DateTime]::UtcNow -lt $attachDeadline) {
            if ($recProc.HasExited) {
                $so = $recOutTask.GetAwaiter().GetResult()
                $se = $recErrTask.GetAwaiter().GetResult()
                throw "battleplan-cli.exe dev record exited early (code $($recProc.ExitCode)): stdout=$so stderr=$se"
            }
            $statusPath = Find-StatusJson $recOutDir
            if ($statusPath) {
                $st = Read-JsonSafe $statusPath
                if ($st -and $st.state -eq 'recording') {
                    $attached = $true
                    break
                }
            }
            Start-Sleep -Milliseconds 250
        }
        if (-not $attached) {
            throw 'Collector did not reach state=recording within 120s.'
        }
        # The Windows CLI waits for its sibling app, which owns the live writer.
        # Older standalone builds run the writer in the CLI process itself.
        $writer = Get-CimInstance Win32_Process -Filter "ParentProcessId = $($recProc.Id) AND Name = 'battleplan.exe'"
        $writerPid = if ($writer) { [int]$writer.ProcessId } else { $recProc.Id }
        Write-Host "[$Tag] Measuring recorder PID=$writerPid"
        Write-Host "[$Tag] Collector attached and recording! status=$statusPath"
    }

    $clk = $clockReader.Sample()
    for ($attempt = 1; $attempt -le 10 -and $clk.paused -ne 0; $attempt++) {
        if ($attempt % 3 -eq 0) {
            [BenchHoi4Win]::PostKey($gameHwnd, 0x1B)
            Start-Sleep -Milliseconds 250
        }
        [BenchHoi4Win]::PostKey($gameHwnd, 0x20)
        Start-Sleep -Milliseconds 700
        $clk = $clockReader.Sample()
    }
    if ($clk.paused -ne 0) {
        throw "Game stayed paused after 10 unpause attempts (hour=$($clk.hour) speed=$($clk.speed) $winInfo)."
    }
    Write-Host "[$Tag] Unpaused: hour=$($clk.hour) speed=$($clk.speed) paused=$($clk.paused). Warming up ${WarmupSeconds}s..."
    Start-Sleep -Seconds $WarmupSeconds

    $sysStart = [BenchSysCpuTimes]::Read()
    $gameCpuStart = Get-ProcCpuSeconds $gamePid
    $recCpuStart = if ($recProc) { Get-ProcCpuSeconds $writerPid } else { $null }
    $clkStart = $clockReader.Sample()
    $qpcStart = [Diagnostics.Stopwatch]::GetTimestamp()
    $statusStartDest = Join-Path $runDir 'status_start.json'
    if ($Mode -eq 'record' -and $statusPath) {
        for ($i = 0; $i -lt 20; $i++) {
            try {
                Copy-Item -LiteralPath $statusPath -Destination $statusStartDest -Force
                break
            } catch {
                Start-Sleep -Milliseconds 50
            }
        }
        if (-not (Test-Path -LiteralPath $statusStartDest -PathType Leaf)) {
            throw "Failed to snapshot status_start.json from $statusPath"
        }
    }

    if ($ThroughHour -gt 0) {
        if ($ThroughHour -le $clkStart.hour) { throw 'ThroughHour must be after the warmup.' }
        Write-Host "[$Tag] Measuring through game hour $ThroughHour from $($clkStart.hour) for up to ${Seconds}s..."
    } else {
        Write-Host "[$Tag] Measuring for ${Seconds}s from hour=$($clkStart.hour)..."
    }
    if ($Mode -eq 'baseline') {
        $mods = (Get-Process -Id $gamePid).Modules | Where-Object { $_.ModuleName -ieq 'collector.dll' }
        if ($mods) { throw "Baseline contaminated: collector.dll is loaded in PID $gamePid!" }
    }
    $endAt = [DateTime]::UtcNow.AddSeconds($Seconds)
    $recPeakMb = 0.0
    $recPeakPrivateMb = 0.0
    $recOsPeakWsMb = 0.0
    $spoolPeakBytes = $null
    $gamePeakMb = 0.0
    $gamePeakPrivateMb = 0.0
    $gameOsPeakWsMb = 0.0
    while ([DateTime]::UtcNow -lt $endAt) {
        $delayMs = 1000
        if ($ThroughHour -gt 0) {
            $now = $clockReader.Sample()
            if ($now -and $now.hour -ge $ThroughHour) { break }
            if ($now -and $now.hour -gt $clkStart.hour) {
                # Shorten only the final polling interval to match campaign lengths on busy hosts.
                $elapsedMs = ([Diagnostics.Stopwatch]::GetTimestamp() - $qpcStart) * 1000.0 / [Diagnostics.Stopwatch]::Frequency
                $msPerHour = $elapsedMs / ($now.hour - $clkStart.hour)
                $remainingMs = ($ThroughHour - $now.hour) * $msPerHour
                $delayMs = [math]::Max(10.0, [math]::Min(1000.0, $remainingMs / 2))
            }
        }
        Start-Sleep -Milliseconds $delayMs
        $gp = Get-ProcCpuSeconds $gamePid
        if (-not $gp) { throw "Game process $gamePid exited during measurement!" }
        if ($gp.WsMb -gt $gamePeakMb) { $gamePeakMb = $gp.WsMb }
        if ($gp.PrivateMb -gt $gamePeakPrivateMb) { $gamePeakPrivateMb = $gp.PrivateMb }
        if ($gp.PeakWsMb -gt $gameOsPeakWsMb) { $gameOsPeakWsMb = $gp.PeakWsMb }
        if ($recProc) {
            if ($recProc.HasExited) { throw 'battleplan-cli.exe dev record exited during measurement!' }
            # Compaction can leave a small tail at detach even after a large backlog.
            $snapshot = Read-JsonSafe $statusPath
            if ($null -ne $snapshot.spool_bytes -and $snapshot.spool_bytes -gt $spoolPeakBytes) {
                $spoolPeakBytes = [long]$snapshot.spool_bytes
            }
            $rp = Get-ProcCpuSeconds $writerPid
            if ($rp) {
                if ($rp.WsMb -gt $recPeakMb) { $recPeakMb = $rp.WsMb }
                if ($rp.PrivateMb -gt $recPeakPrivateMb) { $recPeakPrivateMb = $rp.PrivateMb }
                if ($rp.PeakWsMb -gt $recOsPeakWsMb) { $recOsPeakWsMb = $rp.PeakWsMb }
            }
        }
    }

    $qpcEnd = [Diagnostics.Stopwatch]::GetTimestamp()
    $clkEnd = $clockReader.Sample()
    $gameCpuEnd = Get-ProcCpuSeconds $gamePid
    $recCpuEnd = if ($recProc) { Get-ProcCpuSeconds $writerPid } else { $null }
    $sysEnd = [BenchSysCpuTimes]::Read()

    if ($clkEnd.paused -eq 0) {
        [BenchHoi4Win]::PostKey($gameHwnd, 0x20)
        Start-Sleep -Milliseconds 500
    }
    $statusEndDest = Join-Path $runDir 'status_end.json'
    if ($Mode -eq 'record' -and $statusPath) {
        Start-Sleep -Milliseconds 600
        for ($i = 0; $i -lt 20; $i++) {
            try {
                Copy-Item -LiteralPath $statusPath -Destination $statusEndDest -Force
                break
            } catch {
                Start-Sleep -Milliseconds 50
            }
        }
        if (-not (Test-Path -LiteralPath $statusEndDest -PathType Leaf)) {
            throw "Failed to snapshot status_end.json from $statusPath"
        }
    }

    $wallSec = ($qpcEnd - $qpcStart) / [double][Diagnostics.Stopwatch]::Frequency
    $hoursAdvanced = $clkEnd.hour - $clkStart.hour
    $hoursPerSec = if ($wallSec -gt 0) { $hoursAdvanced / $wallSec } else { 0.0 }

    $gameCpuDelta = $gameCpuEnd.CpuSec - $gameCpuStart.CpuSec
    $gameUserDelta = $gameCpuEnd.UserSec - $gameCpuStart.UserSec
    $gameKernDelta = $gameCpuEnd.KernelSec - $gameCpuStart.KernelSec
    $gameCores = $gameCpuDelta / $wallSec
    $gameMsPerHour = if ($hoursAdvanced -gt 0) { ($gameCpuDelta * 1000.0) / $hoursAdvanced } else { 0.0 }

    $recCpuDelta = if ($recCpuStart -and $recCpuEnd) { $recCpuEnd.CpuSec - $recCpuStart.CpuSec } else { 0.0 }
    $recCores = $recCpuDelta / $wallSec
    $recMsPerHour = if ($hoursAdvanced -gt 0) { ($recCpuDelta * 1000.0) / $hoursAdvanced } else { 0.0 }

    $dIdle = ($sysEnd[0] - $sysStart[0]) / 1e7
    $dKern = ($sysEnd[1] - $sysStart[1]) / 1e7
    $dUser = ($sysEnd[2] - $sysStart[2]) / 1e7
    $sysBusySec = ($dKern - $dIdle) + $dUser
    $sysBusyCores = $sysBusySec / $wallSec
    $otherCores = [math]::Max(0.0, $sysBusyCores - $gameCores - $recCores)

    $finalizeSec = $null
    $bpSizeMb = $null
    $recFinalizePeakWsMb = 0.0
    $recFinalizePeakPrivateMb = 0.0
    if ($Mode -eq 'record' -and $recProc) {
        Write-Host "[$Tag] Detaching recorder..."
        $detWatch = [Diagnostics.Stopwatch]::StartNew()
        $detachOut = & $recorderExe dev detach --out $recOutDir 2>&1
        $detachExit = $LASTEXITCODE
        $recTimedOut = $true
        $waitEnd = [DateTime]::UtcNow.AddMilliseconds(120000)
        while ([DateTime]::UtcNow -lt $waitEnd) {
            $rpFin = Get-ProcCpuSeconds $writerPid
            if ($rpFin) {
                if ($rpFin.WsMb -gt $recFinalizePeakWsMb) { $recFinalizePeakWsMb = $rpFin.WsMb }
                if ($rpFin.PrivateMb -gt $recFinalizePeakPrivateMb) { $recFinalizePeakPrivateMb = $rpFin.PrivateMb }
                if ($rpFin.PeakWsMb -gt $recOsPeakWsMb) { $recOsPeakWsMb = $rpFin.PeakWsMb }
            }
            if ($recProc.WaitForExit(200)) {
                $recTimedOut = $false
                break
            }
        }
        if ($recTimedOut) {
            Write-Warning "battleplan-cli.exe dev record did not exit within 120s after detach; killing PID $($recProc.Id)"
            try { $recProc.Kill(); $recProc.WaitForExit(5000) | Out-Null } catch {}
        }
        $detWatch.Stop()
        $finalizeSec = [math]::Round($detWatch.Elapsed.TotalSeconds, 3)
        [IO.File]::WriteAllText((Join-Path $runDir 'recorder_stdout.log'), $recOutTask.GetAwaiter().GetResult(), $utf8NoBom)
        [IO.File]::WriteAllText((Join-Path $runDir 'recorder_stderr.log'), $recErrTask.GetAwaiter().GetResult(), $utf8NoBom)
        $bp = Get-ChildItem -LiteralPath $recOutDir -Filter '*.battleplan' -File -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($bp) { $bpSizeMb = [math]::Round($bp.Length / 1MB, 2) }
        $failures = New-Object System.Collections.Generic.List[string]
        if ($detachExit -ne 0) { $failures.Add("detach exited $detachExit ($($detachOut | Out-String))") }
        if ($recTimedOut) { $failures.Add('battleplan-cli.exe dev record timed out waiting to exit after detach') }
        elseif ($recProc.ExitCode -ne 0) { $failures.Add("battleplan-cli.exe dev record exited $($recProc.ExitCode)") }
        if (-not $bp -or $bp.Length -le 0) { $failures.Add("no published .battleplan replay found in $recOutDir") }
        if ($failures.Count -gt 0) {
            throw ("Recording failed finalization: " + ($failures -join '; '))
        }
    }

    if ($hoursAdvanced -le 0) {
        throw "Game clock did not advance during measurement (start=$($clkStart.hour), end=$($clkEnd.hour))."
    }
    if ($ThroughHour -gt 0 -and $clkEnd.hour -lt $ThroughHour) {
        throw "Measurement timed out at hour $($clkEnd.hour) before reaching $ThroughHour."
    }
    if ($Mode -eq 'record') {
        $stStartObj = Read-JsonSafe $statusStartDest
        $stEndObj = Read-JsonSafe $statusEndDest
        if (-not $stStartObj -or -not $stEndObj) {
            throw 'Failed to parse status_start.json or status_end.json.'
        }
        $hasStartHours = ($null -ne $stStartObj.PSObject.Properties['hours']) -and (($stStartObj.hours -is [int]) -or ($stStartObj.hours -is [long]))
        $hasEndHours = ($null -ne $stEndObj.PSObject.Properties['hours']) -and (($stEndObj.hours -is [int]) -or ($stEndObj.hours -is [long]))
        if (-not $hasStartHours -or -not $hasEndHours) {
            throw 'Missing or non-integer hours field in status_start.json or status_end.json.'
        }
        $startH = [long]$stStartObj.hours
        $endH = [long]$stEndObj.hours
        if ($startH -lt 0 -or $endH -lt 0 -or ($endH - $startH) -le 0) {
            throw "Invalid or non-advancing collector status hours (start=$startH, end=$endH)."
        }
    }

    $result = [ordered]@{
        tag = $Tag
        scenario = $scenarioLabel
        mode = $Mode
        save = $saveFileName
        save_sha256 = $saveSha
        enabled_mods = @($enabledModIds)
        isolated_profile = $profileDir
        start_hour = $clkStart.hour
        end_hour = $clkEnd.hour
        hours_advanced = $hoursAdvanced
        wall_sec = [math]::Round($wallSec, 3)
        hours_per_sec = [math]::Round($hoursPerSec, 3)
        ms_per_hour_wall = if ($hoursAdvanced -gt 0) { [math]::Round(($wallSec * 1000.0) / $hoursAdvanced, 3) } else { $null }
        game_cpu_sec = [math]::Round($gameCpuDelta, 3)
        game_user_sec = [math]::Round($gameUserDelta, 3)
        game_kern_sec = [math]::Round($gameKernDelta, 3)
        game_cores = [math]::Round($gameCores, 3)
        game_ms_per_hour = [math]::Round($gameMsPerHour, 3)
        game_peak_ws_mb = $gamePeakMb
        game_peak_private_mb = $gamePeakPrivateMb
        game_os_peak_ws_mb = $gameOsPeakWsMb
        rec_cpu_sec = [math]::Round($recCpuDelta, 3)
        rec_cores = [math]::Round($recCores, 3)
        rec_ms_per_hour = [math]::Round($recMsPerHour, 3)
        rec_peak_ws_mb = $recPeakMb
        rec_peak_private_mb = $recPeakPrivateMb
        rec_os_peak_ws_mb = $recOsPeakWsMb
        spool_sampled_peak_bytes = $spoolPeakBytes
        rec_finalize_peak_ws_mb = if ($recFinalizePeakWsMb -gt 0) { $recFinalizePeakWsMb } else { $null }
        rec_finalize_peak_private_mb = if ($recFinalizePeakPrivateMb -gt 0) { $recFinalizePeakPrivateMb } else { $null }
        sys_busy_cores = [math]::Round($sysBusyCores, 3)
        other_sys_cores = [math]::Round($otherCores, 3)
        finalize_sec = $finalizeSec
        battleplan_mb = $bpSizeMb
        run_dir = $runDir
    }
    $resultJson = $result | ConvertTo-Json -Depth 4
    [IO.File]::WriteAllText((Join-Path $runDir 'bench_result.json'), $resultJson, $utf8NoBom)
    Write-Host "=== BENCH RESULT ($Tag) ==="
    Write-Host $resultJson

    if (Test-Path -LiteralPath $analyzeScript -PathType Leaf) {
        & python $analyzeScript (Join-Path $runDir 'bench_result.json')
        if ($LASTEXITCODE -ne 0) {
            throw "bench_analyze.py exited $LASTEXITCODE"
        }
    }
} finally {
    if ($clockReader) { try { $clockReader.Dispose() } catch {} }
    if ($recProc -and -not $recProc.HasExited) {
        try { $recProc.Kill(); $recProc.WaitForExit(5000) | Out-Null } catch {}
    }
    if ($gamePid -gt 0 -and $ExistingPid -eq 0) {
        try {
            Stop-Process -Id $gamePid -Force -ErrorAction SilentlyContinue
            $exitDeadline = [DateTime]::UtcNow.AddSeconds(45)
            while ([DateTime]::UtcNow -lt $exitDeadline) {
                if (-not (Get-Process -Id $gamePid -ErrorAction SilentlyContinue)) { break }
                Start-Sleep -Milliseconds 300
            }
        } catch {}
    }
    if ($lockHeld -and (Test-Path -LiteralPath $lockPath)) {
        $ownerFile = Join-Path $lockPath 'owner'
        if ((Test-Path -LiteralPath $ownerFile -PathType Leaf) -and ([IO.File]::ReadAllText($ownerFile).Trim() -ceq $lockOwnerToken)) {
            Remove-Item -LiteralPath $lockPath -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
