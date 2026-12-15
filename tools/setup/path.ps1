# Windows PowerShell runs this static script with -NoProfile. Pass the path
# as data and preserve expandable entries and the existing registry value type.
$ErrorActionPreference = 'Stop'
function Add-KScriptUserPath($key, [string] $bin) {
    $raw = $key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    $kind = [Microsoft.Win32.RegistryValueKind]::String
    if ($null -ne $raw) {
        $kind = $key.GetValueKind('Path')
        if ($kind -notin 'String', 'ExpandString') { throw 'Unexpected user Path type' }
    }
    foreach ($part in ([string]$raw -split ';')) {
        if ([Environment]::ExpandEnvironmentVariables($part).Trim().Trim('"').TrimEnd('\') -eq $bin) { return }
    }
    if ($kind -eq 'ExpandString' -and $bin.Contains('%')) { throw 'Ambiguous expandable path' }
    $value = if ($raw) { "$bin;$raw" } else { $bin }
    $key.SetValue('Path', $value, $kind)
}
