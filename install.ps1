[CmdletBinding()]
param([switch] $Developer, [switch] $Production, [ValidateNotNullOrEmpty()] [string] $Root, [string] $LibrariesTag,
      [switch] $NoModifyPath, [switch] $Rc, [switch] $Update)

$ErrorActionPreference = 'Stop'
if ($Developer -and $Production) { throw 'Select either -Developer or -Production.' }
if ($PSBoundParameters.ContainsKey('LibrariesTag')) {
    if ($Production) { throw 'Cannot combine -Production with -LibrariesTag.' }
    if ($LibrariesTag -cnotmatch '\Acatalog/[0-9]+\.[0-9]+\z') {
        throw 'Expected -LibrariesTag catalog/NUMBER.NUMBER'
    }
}
$version = '0.25.0'
# The newest release candidate that no final release has ended, or nothing.
$candidate = ''
$release = $version
if ($Rc) {
    if ($candidate -cnotmatch '\A([0-9]+\.[0-9]+\.[0-9]+-(alpha|beta|rc)\.[0-9]+)?\z') {
        throw 'Invalid release candidate line'
    }
    if ($candidate) { $release = $candidate }
    else { "No release candidate is newer than $version. Installing $version." }
}
$repository = 'orimovo/kscript-lang'
$base = "https://github.com/$repository/releases/download/v$release"
$arch = $env:PROCESSOR_ARCHITEW6432
if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
$cpu = switch ($arch) {
    'AMD64' { 'x64' }
    'ARM64' { 'arm64' }
    default { throw "Unsupported Windows architecture $arch" }
}
$profileName = if ($Production) { 'prod' } else { 'dev' }
if ($Update) {
    # The installed CLI embeds this code and supplies its own executable
    # location. Never choose an update target from the current project.
    $cli = $env:KSCRIPT_UPDATE_CLI
    $bin = [IO.Path]::GetDirectoryName($cli)
    $Root = [IO.Path]::GetDirectoryName($bin)
    $marker = [IO.FileInfo]::new([IO.Path]::Combine($bin, '.kscript-install'))
    $current = $env:KSCRIPT_UPDATE_VERSION
    $cpu = $env:KSCRIPT_UPDATE_CPU
    $profileName = $env:KSCRIPT_UPDATE_PROFILE
    if ($PSBoundParameters.Count -ne 1 -or $cli -notmatch '^(?:[A-Za-z]:\\|\\\\).+\\bin\\kscript\.exe\z' -or
        $cpu -cnotin 'x64','arm64' -or $profileName -cnotin 'prod','dev' -or
        -not $marker.Exists -or $marker.Length -ne ($current.Length + 1) -or
        ($marker.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        ([IO.File]::GetAttributes($bin) -band [IO.FileAttributes]::ReparsePoint) -or
        ([IO.File]::GetAttributes($cli) -band [IO.FileAttributes]::ReparsePoint) -or
        [IO.File]::ReadAllText($marker.FullName) -cne ($current + [char]10)) {
        throw 'Expected a managed KScript installation.'
    }
}
$asset = "kscript-setup-windows-$cpu-$profileName.exe"
# The curl of Windows, by its full name: never one that a folder or PATH holds.
$windows = [IO.Path]::DirectorySeparatorChar -eq '\'
$curl = if ($windows) { [IO.Path]::Combine([Environment]::SystemDirectory, 'curl.exe') } else { 'curl' }
if ($windows -and -not [IO.File]::Exists($curl)) {
    throw "Install.ps1 needs curl.exe of Windows. Or download $asset from $base"
}
$temp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $temp

function Get-KScriptAsset([string] $Name, [int] $Limit) {
    $file = Join-Path $temp $Name
    # An update says nothing of curl's own: it can repeat a proxy with its password.
    $quiet = if ($Update) { '-fsL' } else { '-fsSL' }
    $options = @('-q', $quiet, '--proto', '=https', '--proto-redir', '=https', '--max-redirs', '5',
                 '--max-time', '120', '--max-filesize', "$Limit", '--user-agent', 'kscript-setup')
    # Windows curl reads no CURL_CA_BUNDLE, and refuses a certificate whose
    # revocation it cannot ask about, which the earlier downloader did not.
    if ($windows) {
        $options += '--ssl-revoke-best-effort'
        if ($env:CURL_CA_BUNDLE) { $options += @('--cacert', $env:CURL_CA_BUNDLE) }
    }
    & $curl @options -o $file "$base/$Name"
    if ($LASTEXITCODE -ne 0) { throw "Could not download $Name (curl error $LASTEXITCODE)" }
    if ((Get-Item -LiteralPath $file).Length -gt $Limit) { throw "Oversized $Name" }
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

function Remove-RunningImage {
    $work = [IO.Path]::Combine($Root, '.kscript-setup')
    $busy = [IO.Path]::Combine($work, 'running.exe')
    if (-not [IO.File]::Exists($busy)) { return }
    # Setup has already verified and promoted the replacement. The Windows
    # loader holds the previous image until the calling CLI exits.
    $cleanup = @'
try {
    $caller = [Diagnostics.Process]::GetProcessById([int]$env:KSCRIPT_UPDATE_PID)
    if (-not $caller.WaitForExit(30000)) { exit 1 }
} catch [ArgumentException] {}
[IO.File]::Delete($env:KSCRIPT_UPDATE_BUSY)
[IO.Directory]::Delete([IO.Path]::GetDirectoryName($env:KSCRIPT_UPDATE_BUSY))
'@
    $info = [Diagnostics.ProcessStartInfo]::new()
    $info.FileName = [IO.Path]::Combine($PSHOME, 'powershell.exe')
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $info.EnvironmentVariables['KSCRIPT_UPDATE_BUSY'] = $busy
    $info.Arguments = '-NoProfile -NonInteractive -EncodedCommand ' +
        [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($cleanup))
    [Diagnostics.Process]::Start($info).Dispose()
}

try {
    if ($Update) {
        # Without a release, install.sh is printed for the command to read.
        # It is data, never run.
        $target = $env:KSCRIPT_UPDATE_TARGET
        if (-not $target) {
            $base = "https://raw.githubusercontent.com/$repository/main"
            Get-KScriptAsset 'install.sh' 65536
            [Console]::Out.Write([IO.File]::ReadAllText((Join-Path $temp 'install.sh')))
            return
        }
        if ($target -cnotmatch '\A[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?\z') {
            throw 'Invalid KScript release version.'
        }
        $base = "https://github.com/$repository/releases/download/v$target"
    }
    Get-KScriptAsset SHA256SUMS 65536
    Get-VerifiedAsset $asset 33554432
    $exe = Join-Path $temp $asset
    if ($Update) {
        $again = @(if ($env:KSCRIPT_UPDATE_AGAIN) { '--again' })
        & $exe --root $Root --no-modify-path --upgrade-from $current $target $profileName @again | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "KScript installer exited with $LASTEXITCODE" }
        Remove-RunningImage
        return
    }
    $options = @()
    if ($Root) { $options += @('--root', $Root) }
    if ($NoModifyPath) { $options += '--no-modify-path' }
    if ($Production) {
        $options += '--production'
    } else {
        $libraries = 'https://github.com/orimovo/kscript-libraries/releases'
        # The catalogue that each release was tested with, the final one and then
        # the newest candidate. cut_release.py copies them from catalogue.json.
        $pinnedTag = 'catalog/1430.1'
        $pinnedSha256 = 'ed03e1f37dca1fa38f400d63c208078933dfaa1606e73abdc70d788005270efe'
        $candidateTag = 'catalog/1405.1'
        $candidateSha256 = 'e7aa72ad3147c9d018f48ae245ee52fc60d7c0cc3d80aa793925bd5e938965dd'
        if ($Rc -and $candidate) {
            $pinnedTag = $candidateTag
            $pinnedSha256 = $candidateSha256
        }
        $base = "$libraries/download/$(if ($LibrariesTag) { $LibrariesTag } else { $pinnedTag })"
        Remove-Item -LiteralPath (Join-Path $temp 'SHA256SUMS')
        Get-KScriptAsset SHA256SUMS 65536
        Get-VerifiedAsset kscript-libraries-v1.json 16777216
        if (-not $LibrariesTag -and -not (@(Get-Content -LiteralPath (Join-Path $temp 'SHA256SUMS')) -ccontains "$pinnedSha256  kscript-libraries-v1.json")) {
            throw "The library catalogue does not match $pinnedTag"
        }
        Get-VerifiedAsset kscript-ide.vsix 131072
        # A signed catalogue lists its index and signature. The CLI verifies them.
        if (Select-String -LiteralPath (Join-Path $temp 'SHA256SUMS') -Pattern '  kscript-registry-v1\.json$' -Quiet) {
            Get-VerifiedAsset kscript-registry-v1.json 16384
            Get-VerifiedAsset kscript-registry-v1.sig 64
        }
        foreach ($list in 'rights-v1:262144', 'rights-v2:262144', 'withdrawn-v1:262144', 'packages-v1:4194304') {
            $name, $limit = $list.Split(':')
            $name = "kscript-$name.json"
            if (Select-String -LiteralPath (Join-Path $temp 'SHA256SUMS') -Pattern "  $([regex]::Escape($name))`$" -Quiet) {
                Get-VerifiedAsset $name ([int]$limit)
            }
        }
        # The developer profile has the services of its catalogue. Setup takes
        # them by a variable, which the setup of an earlier release ignores.
        Remove-Item Env:KSCRIPT_SETUP_SERVICES -ErrorAction SilentlyContinue
        $services = "kscript-services-windows-$cpu.exe"
        if (Select-String -LiteralPath (Join-Path $temp 'SHA256SUMS') -Pattern "  $([regex]::Escape($services))`$" -Quiet) {
            Get-VerifiedAsset $services 33554432
            $env:KSCRIPT_SETUP_SERVICES = Join-Path $temp $services
        }
        # The libraries, which setup puts in the store. The installed kscript
        # checks them against the signed index, so a lost download only means
        # that they come on first use.
        Remove-Item Env:KSCRIPT_SETUP_BUNDLE -ErrorAction SilentlyContinue
        $index = Join-Path $temp 'kscript-registry-v1.json'
        if ((Test-Path -LiteralPath $index) -and (Select-String -LiteralPath $index -SimpleMatch '"kscript-bundle-v1.zip"' -Quiet)) {
            try {
                Get-KScriptAsset kscript-bundle-v1.zip 33554432
                $env:KSCRIPT_SETUP_BUNDLE = Join-Path $temp 'kscript-bundle-v1.zip'
            } catch {
                Write-Host 'The libraries could not be downloaded. They come on first use or with kscript update.'
            }
        }
        $options += @('--catalog', (Join-Path $temp 'kscript-libraries-v1.json'),
                      '--editor', (Join-Path $temp 'kscript-ide.vsix'))
        if ($Developer) { $options += '--developer' }
    }
    try { & $exe @options }
    finally { Remove-Item Env:KSCRIPT_SETUP_SERVICES, Env:KSCRIPT_SETUP_BUNDLE -ErrorAction SilentlyContinue }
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
