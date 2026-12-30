[CmdletBinding(PositionalBinding = $false)]
param([ValidateNotNullOrEmpty()] [string] $Root, [switch] $NoModifyPath)

$ErrorActionPreference = 'Stop'

function Get-KScriptAttributes([string] $File) {
    try { $attributes = [IO.File]::GetAttributes($File) }
    catch [IO.FileNotFoundException], [IO.DirectoryNotFoundException] { return }
    if ($attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Refusing linked path $File"
    }
    return $attributes
}

function Test-KScriptDirectory([IO.DirectoryInfo] $Directory) {
    if ($Directory.Parent -and !(Test-KScriptDirectory $Directory.Parent)) { return $false }
    $attributes = Get-KScriptAttributes $Directory.FullName
    if ($null -eq $attributes) { return $false }
    if (!($attributes -band [IO.FileAttributes]::Directory)) {
        throw "Invalid directory $Directory"
    }
    return $true
}

# Setup writes a literal directory. Leave quoted or expandable user entries
# alone, preserve empty fields and keep the existing registry value type.
function Remove-KScriptPath([string] $Value, [string] $Bin) {
    $parts = $Value.Split(';')
    $keep = foreach ($part in $parts) {
        if (![string]::Equals($part, $Bin, [StringComparison]::OrdinalIgnoreCase)) { $part }
    }
    return ($keep -join ';')
}

function Remove-KScriptUserPath($Key, [string] $Bin) {
    $raw = $Key.GetValue('Path', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    if ($null -eq $raw) { return }
    $kind = $Key.GetValueKind('Path')
    if ($kind -notin 'String', 'ExpandString') { throw 'Unexpected user Path type' }
    $value = Remove-KScriptPath $raw $Bin
    if ($value -cne $raw) { $Key.SetValue('Path', $value, $kind) }
}

$custom = $PSBoundParameters.ContainsKey('Root')
if (!$custom -or $Root -match '^~[\\/]') {
    if (![IO.Path]::IsPathRooted($env:USERPROFILE)) { throw 'Cannot find home directory. Use -Root DIR.' }
    $folder = if ($custom) { $Root.Substring(2) } else { '.kscript' }
    $Root = [IO.Path]::Combine($env:USERPROFILE, $folder)
}
if ([string]::IsNullOrWhiteSpace($Root) -or $Root -eq '~' -or
    $Root -match '[\x00-\x1f]|(^|[\\/])\.\.([\\/]|$)') {
    throw 'Unsafe install root'
}
if (![IO.Path]::IsPathRooted($Root)) { $Root = [IO.Path]::Combine($PWD.ProviderPath, $Root) }
# Only local drive paths on Windows. Reject device paths, streams and aliases
# that Win32 would silently shorten to a different directory.
if ([IO.Path]::DirectorySeparatorChar -eq '\' -and
    ($Root -notmatch '^[a-z]:[\\/][^:]*$' -or $Root -match '( |[^\\/]\.)([\\/]|$)')) {
    throw 'Expected a local install directory'
}
$directory = [IO.DirectoryInfo]::new([IO.Path]::GetFullPath($Root))
$Root = $directory.FullName.TrimEnd('\', '/')
if (!$directory.Parent -or $Root -eq ([string]$env:USERPROFILE).TrimEnd('\', '/')) { throw 'Unsafe install root' }
if (!(Test-KScriptDirectory $directory)) { Write-Output 'KScript is already absent.'; return }

# Share the native setup lock. CreateNew fails if setup left a directory or
# another remover holds the file. Never clean a previous installation backup.
$lockPath = [IO.Path]::Combine($Root, '.kscript-setup')
try {
    $lock = [IO.FileStream]::new($lockPath,
        [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::None,
        4096, [IO.FileOptions]::DeleteOnClose)
} catch {
    throw "Cannot acquire setup lock $lockPath. After an interrupted setup it can hold your own files: look inside and move them out before you delete it. ($($_.Exception.Message))"
}
try {
    $bin = [IO.Path]::Combine($Root, 'bin')
    if (!(Test-KScriptDirectory $bin)) { Write-Output 'KScript is already absent.'; return }
    $marker = [IO.Path]::Combine($bin, '.kscript-install')
    $names = 'kscript.exe', 'kscript-fmt.exe', 'kscript-css.exe', 'kscript-libraries-v1.json', 'kscript-ide.vsix',
             'kscript-registry-v1.json', 'kscript-registry-v1.sig', 'kscript-rights-v1.json'
    # Only a developer setup installs the services.
    if ([IO.File]::Exists([IO.Path]::Combine($bin, 'kscript-libraries-v1.json'))) { $names += 'kscript-services.exe' }
    $files = foreach ($name in $names) {
        [IO.Path]::Combine($bin, $name)
    }
    foreach ($file in @($marker) + $files) {
        $attributes = Get-KScriptAttributes $file
        if ($null -eq $attributes) { continue }
        if ($attributes -band [IO.FileAttributes]::Directory) { throw "Invalid file $file" }
        if (![IO.File]::Exists($marker)) { throw "Refusing unmanaged files in $bin" }
    }
    if (![IO.File]::Exists($marker)) { Write-Output 'KScript is already absent.'; return }
    if ([IO.FileInfo]::new($marker).Length -gt 64 -or
        [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($marker)) -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?\n\z') {
        throw "Invalid install marker $marker"
    }
    # Releases kept by `kscript version`: the same files, a folder for each.
    $versions = [IO.Path]::Combine($Root, 'versions')
    if (Test-KScriptDirectory $versions) {
        # A linked folder is not a kept release: leave it and what it points at.
        $linked = [IO.FileAttributes]::ReparsePoint
        foreach ($kept in [IO.Directory]::GetDirectories($versions)) {
            if ([IO.File]::GetAttributes($kept) -band $linked) { continue }
            $keptBin = [IO.Path]::Combine($kept, 'bin')
            if (![IO.Directory]::Exists($keptBin)) { continue }
            if ([IO.File]::GetAttributes($keptBin) -band $linked) { continue }
            if (![IO.File]::Exists([IO.Path]::Combine($keptBin, '.kscript-install'))) { continue }
            foreach ($file in @($files) + $marker) {
                [IO.File]::Delete([IO.Path]::Combine($keptBin, [IO.Path]::GetFileName($file)))
            }
            foreach ($folder in $keptBin, $kept) {
                if (![IO.Directory]::GetFileSystemEntries($folder).Length) { [IO.Directory]::Delete($folder) }
            }
        }
        # Left by an install or a removal that was stopped: .X.PID.tmp and .gone.
        $stopped = '^\.(default|[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?)\.[0-9]+\.(tmp|gone)$'
        foreach ($left in [IO.Directory]::GetFileSystemEntries($versions)) {
            if ([IO.Path]::GetFileName($left) -cnotmatch $stopped) { continue }
            $attributes = [IO.File]::GetAttributes($left)
            if ($attributes -band $linked) { continue }
            if ($attributes -band [IO.FileAttributes]::Directory) { [IO.Directory]::Delete($left, $true) }
            else { [IO.File]::Delete($left) }
        }
        [IO.File]::Delete([IO.Path]::Combine($versions, 'default'))
        if (![IO.Directory]::GetFileSystemEntries($versions).Length) { [IO.Directory]::Delete($versions) }
    }
    # The library sets of `kscript update`: libraries\VERSION\N.M. Only the
    # files of a set are removed, and then the folders that are empty.
    $libraries = [IO.Path]::Combine($Root, 'libraries')
    if (Test-KScriptDirectory $libraries) {
        $linked = [IO.FileAttributes]::ReparsePoint
        $releases = @([IO.Directory]::GetDirectories($libraries) |
            Where-Object { !([IO.File]::GetAttributes($_) -band $linked) })
        $sets = @(foreach ($release in $releases) { [IO.Directory]::GetDirectories($release) })
        # .stage and .old are sets too: an update that was stopped left them.
        $sets += @($releases | Where-Object { [IO.Path]::GetFileName($_) -cin '.stage', '.old' })
        foreach ($set in $sets) {
            if ([IO.File]::GetAttributes($set) -band $linked) { continue }
            foreach ($name in 'kscript-libraries-v1.json', 'kscript-ide.vsix', 'kscript-registry-v1.json',
                    'kscript-registry-v1.sig', 'kscript-rights-v1.json', 'kscript-services.exe') {
                $file = [IO.Path]::Combine($set, $name)
                if ([IO.File]::Exists($file)) { [IO.File]::Delete($file) }
            }
            if ([IO.Directory]::Exists($set) -and ![IO.Directory]::GetFileSystemEntries($set).Length) {
                [IO.Directory]::Delete($set)
            }
        }
        $lock_ = [IO.Path]::Combine($libraries, '.lock')
        if ([IO.File]::Exists($lock_)) { [IO.File]::Delete($lock_) }
        foreach ($folder in @($releases) + $libraries) {
            if ([IO.Directory]::Exists($folder) -and ![IO.Directory]::GetFileSystemEntries($folder).Length) {
                [IO.Directory]::Delete($folder)
            }
        }
    }
    # Leave the marker available for a retry if Windows has a busy executable.
    foreach ($file in $files) { [IO.File]::Delete($file) }
    if (!$custom -and !$NoModifyPath -and !$bin.Contains(';')) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
        if ($key) {
            try { Remove-KScriptUserPath $key $bin } finally { $key.Dispose() }
        }
        $env:Path = Remove-KScriptPath $env:Path $bin
    }
    [IO.File]::Delete($marker)
    $left = [IO.Directory]::GetFileSystemEntries($bin)
    if (!$left.Length) { [IO.Directory]::Delete($bin) }
    Write-Output "Removed KScript from $bin."
    if ($left.Length) {
        Write-Output "Left in $bin, not installed by KScript. Move these out before you install here again:"
        foreach ($entry in $left) { [IO.Path]::GetFileName($entry) }
    }
} finally { $lock.Dispose() }
