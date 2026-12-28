param(
    [Parameter(Mandatory)][string]$Local,
    [Parameter(Mandatory)][string]$Roaming,
    [Parameter(Mandatory)][ValidateSet('0', '1')][string]$RemoveSettings
)

$ErrorActionPreference = 'Stop'

function Test-MapCache([IO.FileInfo]$File) {
    $stream = $File.OpenRead()
    try {
        $header = New-Object byte[] 8
        return $stream.Read($header, 0, 8) -eq 8 -and
            [Text.Encoding]::ASCII.GetString($header, 0, 7) -ceq 'BPCACHE' -and $header[7] -in 1, 2
    } finally {
        $stream.Dispose()
    }
}

function Clear-Folder([IO.DirectoryInfo]$Folder, [hashtable]$Rules) {
    if (-not $Folder.Exists -or ($Folder.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        return
    }
    $filter = if ($Rules.Filter) { $Rules.Filter } else { '*' }
    foreach ($item in $Folder.GetFileSystemInfos($filter)) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            continue
        }
        if ($item -is [IO.DirectoryInfo]) {
            foreach ($name in $Rules.Children.Keys) {
                if ($item.Name -match "^($name)$") {
                    Clear-Folder $item $Rules.Children[$name]
                    break
                }
            }
            continue
        }
        $owned = $Rules.Files -and $item.Name -match "^($($Rules.Files))$"
        if ($Rules.Settings -and $item.Name -match "^($($Rules.Settings))\.json(\.[0-9]+\.[0-9]+\.tmp)?$") {
            $owned = $RemoveSettings -eq '1' -or $item.Extension -eq '.tmp'
        }
        $owned = $owned -or ($Rules.Empty -and $item.Length -eq 0 -and $item.Name -match "^($($Rules.Empty))$")
        if ($owned -or ($Rules.MapEntries -and $item.Name -match "^($($Rules.MapEntries))$" -and (Test-MapCache $item))) {
            $item.Delete()
        }
    }
    if (-not $Folder.EnumerateFileSystemInfos().GetEnumerator().MoveNext()) {
        $Folder.Delete()
    }
}

$cutOff = '\.tmp\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)|\..+\.blood-tmp-[0-9]+-[0-9]+'
$contentFiles = "$cutOff|" + 'content-hashes-v1\.json|content-hashes\.lock|content-hashes-v[2-4]\.bin(\.[0-9]+\.[0-9]+\.tmp)?|localisation-[\w-]+-(battleplan(-recorder|-cli)?|viewer|replay-desktop)\.(bin|[0-9]+-[0-9]+\.tmp)|(provinces|regions|texts|states|movement)-[a-f0-9]{16}\.bin|stages\.bin'
$savedMapData = @{ '[\w-]+' = @{ MapEntries = "$cutOff|" + '.+\.bin' } }
$ourPieces = @{ Files = "$cutOff|" + '[\w-]+\.bin' }
$contentFolders = @{
    'layers|shaders|map' = $ourPieces
    'fact-chunks' = @{ Files = "$cutOff|" + '[a-f0-9]{64}(\.[0-9]+\.tmp)?' }
    'form-cache' = @{ Children = @{
        '[a-f0-9]{32}' = @{ Files = '\.active|\.used|\.bp-form-cache|[\w-]+\.(form|rows|bin)(\.[0-9]+\.[0-9]+\.tmp)?' }
    } }
    'map-cache' = @{ Children = @{
        '(?!stacks$)[\w-]+' = @{ Files = $cutOff; MapEntries = '.*\.bin' }
        'stacks' = @{ Children = @{
            '\.locks' = @{ Empty = '[a-f0-9]{3}' }
            '[a-f0-9]{16}' = @{ Children = @{
                'recorded|installed-([a-f0-9]{16}(-([a-f0-9]{16}|none))?|none)' = @{ Children = $savedMapData }
            } }
        } }
    } }
}
$desktopFiles = "$cutOff|" + 'instance\.lock|library-index\.json|gpu-startup\.json|scene-pipeline-cache\.bin|pipelines\.bin|(library-index|gpu-startup|scene-pipeline-cache)\.tmp\.[0-9]+'
$desktopFolders = @{
    'viewer' = @{ Files = $contentFiles; Children = $contentFolders }
    'shaders|map' = $ourPieces
    'artwork' = @{ Files = "$cutOff|" + '[a-f0-9]{32}\.png(\.[0-9]+-[0-9]+\.part)?' }
    'shader-cache' = @{ Children = @{
        'v[12]' = @{ Files = "$cutOff|" + '[a-f0-9]{64}\.bin' }
    } }
    'driver-shaders' = @{ Children = @{
        'GLCache' = @{ Children = @{ '[a-f0-9]{32}' = @{ Children = @{
            '[a-f0-9]{16}' = @{ Files = '[a-f0-9]{16}\.(bin|toc)' }
        } } } }
    } }
}

Clear-Folder (Join-Path $Local 'BattlePlan') @{
    Files = "$desktopFiles|folders\.json\.lock|map-settings\.lock|reopen-after-update\.json(\.[0-9]+\.[0-9]+\.tmp)?"
    Settings = 'folders|map-settings|updates|recorder'
    Children = $desktopFolders + @{
        'recorder' = @{
            Files = "$contentFiles|settings\.json\.lock|session-facts-[a-f0-9]{16}\.bin(\.tmp)?"
            Settings = 'settings'
            Children = $contentFolders
        }
        'agent' = @{ Children = @{
            'cache' = @{ Files = $desktopFiles; Children = $desktopFolders }
        } }
        'update-stage' = @{
            Files = 'stage\.lock'
            Children = @{ 'run-[0-9]+-[0-9]+' = @{ Files = 'battleplan-[a-z0-9.-]+-setup\.exe' } }
        }
        'captures' = @{ Filter = 'recording-names.lock'; Files = 'recording-names\.lock' }
    }
}
$documents = 'settings|pages|campaign-notes|content|export|video'
Clear-Folder (Join-Path $Roaming 'BattlePlan') @{
    Files = "(instance|$documents)\.lock|\.($documents)\.json\.blood-tmp-[0-9]+-[0-9]+"
    Settings = $documents
    Children = @{ 'export-stages' = @{ Files = 'job-[0-9]+-[0-9]+\.stage' } }
}

if ($RemoveSettings -eq '1') {
    $levelDb = @{ Files = 'CURRENT|LOCK|LOG(\.old)?|MANIFEST-[0-9]+|[0-9]+\.(ldb|sst|log|dbtmp)' }
    $backdrops = @{ Children = @{
        '[0-9]+' = @{ Children = @{ '[a-f0-9]{2}' = @{ Files = '[a-f0-9]+' } } }
    } }
    $stores = @{
        'Local Storage' = @{ Children = @{ 'leveldb' = $levelDb } }
        'IndexedDB' = @{ Children = @{
            'https?_tauri\.localhost_0\.indexeddb\.leveldb' = $levelDb
            'https?_tauri\.localhost_0\.indexeddb\.blob' = $backdrops
        } }
    }
    foreach ($app in 'local.battleplan.replay', 'local.battleplan.recorder') {
        Clear-Folder (Join-Path $Local $app) @{
            Children = @{ 'EBWebView' = @{ Children = @{ 'Default' = @{ Children = $stores } } } }
        }
    }
}
