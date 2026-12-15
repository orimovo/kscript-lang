[CmdletBinding()]
param([switch] $Developer, [switch] $Production, [string] $Root)

$ErrorActionPreference = 'Stop'
if ($Developer -and $Production) { throw 'Select either -Developer or -Production.' }
$version = '0.1.1'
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

try {
    Get-KScriptAsset SHA256SUMS 65536
    $lines = @(Get-Content -LiteralPath (Join-Path $temp 'SHA256SUMS') |
        Where-Object { $_ -cmatch ('^[0-9a-f]{64}  ' + [regex]::Escape($asset) + '$') })
    if ($lines.Count -ne 1) { throw "Expected one SHA256SUMS entry for $asset" }
    Get-KScriptAsset $asset 33554432
    $exe = Join-Path $temp $asset
    # Also works when the optional PowerShell utility module is unavailable.
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $file = [IO.File]::OpenRead($exe)
        try {
            $digest = [BitConverter]::ToString($sha.ComputeHash($file)).Replace('-', '')
        } finally { $file.Dispose() }
    } finally { $sha.Dispose() }
    if ($digest -ne $lines[0].Substring(0, 64)) {
        throw "SHA-256 mismatch for $asset"
    }
    $options = @()
    if ($Root) { $options += @('--root', $Root) }
    if ($Developer) { $options += '--developer' }
    if ($Production) { $options += '--production' }
    & $exe @options
    if ($LASTEXITCODE -ne 0) { throw "KScript installer exited with $LASTEXITCODE" }
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}
