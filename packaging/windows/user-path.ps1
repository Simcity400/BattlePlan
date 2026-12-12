param(
    [ValidateSet('add', 'remove')][string]$Action,
    [string]$Folder,
    [string]$InstallKey
)

function Test-SameFolder([string]$Entry, [string]$Folder) {
    $Entry.TrimEnd('\') -ieq $Folder.TrimEnd('\')
}

function Add-PathEntry([string]$Value, [string]$Folder) {
    if (@($Value -split ';' | Where-Object { Test-SameFolder $_ $Folder }).Count -gt 0) {
        return $null
    }
    if ($Value -eq '') {
        return $Folder
    }
    if ($Value.EndsWith(';')) {
        return "$Value$Folder;"
    }
    "$Value;$Folder"
}

function Remove-PathEntry([string]$Value, [string]$Folder, [string]$Owned) {
    if (-not $Owned -or -not (Test-SameFolder $Owned $Folder)) {
        return $null
    }
    [Collections.Generic.List[string]]$parts = $Value -split ';'
    if (-not $parts.Remove($Owned)) {
        return $null
    }
    $parts -join ';'
}

if ($MyInvocation.InvocationName -eq '.') {
    return
}

if (-not $Folder -or -not $InstallKey) {
    exit 2
}

$ErrorActionPreference = 'Stop'
$root = [Microsoft.Win32.RegistryKey]::OpenBaseKey('CurrentUser', 'Registry64')
try {
    $install = $root.OpenSubKey($InstallKey, $true)
    if ($null -eq $install) {
        exit 2
    }
    $key = $root.CreateSubKey('Environment')
    $present = $key.GetValueNames() -contains 'Path'
    $value = if ($present) { [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } else { '' }
    $kind = if ($present) { $key.GetValueKind('Path') } else { [Microsoft.Win32.RegistryValueKind]::ExpandString }
    $next = if ($Action -eq 'add') {
        Add-PathEntry $value $Folder
    } else {
        Remove-PathEntry $value $Folder $install.GetValue('AddedToPath', '')
    }
    if ($null -eq $next) {
        exit 0
    }
    if ($next -eq '') {
        $key.DeleteValue('Path', $false)
    } else {
        $key.SetValue('Path', $next, $kind)
    }
    if ($Action -eq 'add') {
        $install.SetValue('AddedToPath', $Folder)
    }
} finally {
    if ($key) { $key.Close() }
    if ($install) { $install.Close() }
    $root.Close()
}
