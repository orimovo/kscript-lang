[CmdletBinding()]
param([switch] $Developer, [switch] $Production, [ValidateNotNullOrEmpty()] [string] $Root, [string] $LibrariesTag,
      [switch] $NoModifyPath)

$ErrorActionPreference = 'Stop'
if ($Developer -and $Production) { throw 'Select either -Developer or -Production.' }
if ($PSBoundParameters.ContainsKey('LibrariesTag')) {
    if ($Production) { throw 'Cannot combine -Production with -LibrariesTag.' }
    if ($LibrariesTag -cnotmatch '\Acatalog/[0-9]+\.[0-9]+\z') {
        throw 'Expected -LibrariesTag catalog/NUMBER.NUMBER'
    }
}
$version = '0.1.5'
$base = "https://github.com/orimovo/kscript-lang/releases/download/v$version"
$arch = $env:PROCESSOR_ARCHITEW6432
if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
$cpu = switch ($arch) {
    'AMD64' { 'x64' }
    'ARM64' { 'arm64' }
    default { throw "Unsupported Windows architecture $arch" }
}
$profileName = if ($Production) { 'prod' } else { 'dev' }
$asset = "kscript-setup-windows-$cpu-$profileName.exe"
$temp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $temp

function Get-KScriptAsset([string] $Name, [int] $Limit) {
    $uri = [uri]"$base/$Name"
    for ($n = 0; $n -lt 6; $n++) {
        if ($uri.Scheme -ne 'https') { throw 'Insecure release redirect' }
        $request = [Net.WebRequest]::Create($uri)
        $request.AllowAutoRedirect = $false
        $request.UserAgent = 'kscript-setup'
        $request.Timeout = 120000
        $response = $request.GetResponse()
        try {
            if ([int]$response.StatusCode -in 301,302,303,307,308) {
                $uri = [uri]::new($uri, $response.Headers['Location'])
                continue
            }
            if ([int]$response.StatusCode -ne 200 -or $response.ContentLength -gt $Limit) {
                throw "Invalid response for $Name"
            }
            $file = [IO.File]::Open((Join-Path $temp $Name), [IO.FileMode]::CreateNew)
            try {
                $stream = $response.GetResponseStream()
                $buffer = [byte[]]::new(32768)
                while (($count = $stream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                    if ($file.Length + $count -gt $Limit) { throw "Oversized $Name" }
                    $file.Write($buffer, 0, $count)
                }
            } finally { $file.Dispose() }
            return
        } finally { $response.Dispose() }
    }
    throw 'Too many redirects'
}

function Get-VerifiedAsset([string] $Name, [int] $Limit) {
    $lines = @(Get-Content -LiteralPath (Join-Path $temp 'SHA256SUMS') |
        Where-Object { $_ -cmatch ('^[0-9a-f]{64}  ' + [regex]::Escape($Name) + '$') })
    if ($lines.Count -ne 1) { throw "Expected one SHA256SUMS entry for $Name" }
    Get-KScriptAsset $Name $Limit
    # Also works when the optional PowerShell utility module is unavailable.
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $file = [IO.File]::OpenRead((Join-Path $temp $Name))
        try {
            $digest = [BitConverter]::ToString($sha.ComputeHash($file)).Replace('-', '')
        } finally { $file.Dispose() }
    } finally { $sha.Dispose() }
    if ($digest -ne $lines[0].Substring(0, 64)) {
        throw "SHA-256 mismatch for $Name"
    }
}

try {
    Get-KScriptAsset SHA256SUMS 65536
    Get-VerifiedAsset $asset 33554432
    $exe = Join-Path $temp $asset
    $options = @()
    if ($Root) { $options += @('--root', $Root) }
    if ($NoModifyPath) { $options += '--no-modify-path' }
    if ($Production) {
        $options += '--production'
    } else {
        $libraries = 'https://github.com/orimovo/kscript-libraries/releases'
        $base = if ($LibrariesTag) { "$libraries/download/$LibrariesTag" } else { "$libraries/latest/download" }
        Remove-Item -LiteralPath (Join-Path $temp 'SHA256SUMS')
        Get-KScriptAsset SHA256SUMS 65536
        Get-VerifiedAsset kscript-libraries-v1.json 4194304
        Get-VerifiedAsset kscript-ide.vsix 65536
        $options += @('--catalog', (Join-Path $temp 'kscript-libraries-v1.json'),
                      '--editor', (Join-Path $temp 'kscript-ide.vsix'))
        if ($Developer) { $options += '--developer' }
    }
    & $exe @options
    if ($LASTEXITCODE -ne 0) { throw "KScript installer exited with $LASTEXITCODE" }
    if (-not $Root -and -not $NoModifyPath) {
        $bin = Join-Path $env:USERPROFILE '.kscript\bin'
        if (-not $bin.Contains(';') -and ($env:Path -split ';') -notcontains $bin) {
            $env:Path = if ($env:Path) { "$bin;$env:Path" } else { $bin }
        }
    }
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}
