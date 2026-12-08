param(
    [ValidateSet('add', 'remove')][string]$Action,
    [string]$Folder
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

function Remove-PathEntry([string]$Value, [string]$Folder) {
    $parts = @($Value -split ';')
    $kept = @($parts | Where-Object { -not (Test-SameFolder $_ $Folder) })
    if ($kept.Count -eq $parts.Count) {
        return $null
    }
    $kept -join ';'
}

if ($MyInvocation.InvocationName -eq '.') {
    return
}

if (-not $Folder) {
    exit 2
}

$key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
if ($null -eq $key) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
}
try {
    $present = $key.GetValueNames() -contains 'Path'
    $value = if ($present) { [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) } else { '' }
    $kind = if ($present) { $key.GetValueKind('Path') } else { [Microsoft.Win32.RegistryValueKind]::ExpandString }
    $next = if ($Action -eq 'add') { Add-PathEntry $value $Folder } else { Remove-PathEntry $value $Folder }
    if ($null -eq $next) {
        exit 0
    }
    if ($next -eq '') {
        $key.DeleteValue('Path', $false)
    } else {
        $key.SetValue('Path', $next, $kind)
    }
} finally {
    $key.Close()
}
