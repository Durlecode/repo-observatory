<#
.SYNOPSIS
Create a disposable, white-label Windows benchmark workspace for Repo Observatory.

.DESCRIPTION
Builds a realistic local workspace (default: 60 Git repositories + 2 non-Git
folders) with local bare origins outside the scanned root in <Target>-remotes.
Zero network access is used.

Includes:
  - 6 showcase repositories (submodule divergence, linked worktree, staged/unstaged/untracked,
    unresolved merge conflict, ahead/behind, merged + [gone] branches, AGENTS.md)
  - 7 CRLF / core.autocrlf regression repositories (stale index stat-cache + local override)
  - Remaining bulk repositories across multiple languages and states
  - Staggered commit and .git metadata timestamps across 4 age buckets
    (recent-5m, today-2h, this-week-2d, older-18d)
  - A JSON manifest written outside the scanned root (<Target>-remotes\.support\manifest.json)

Compatible with both Windows PowerShell 5.1 and PowerShell 7+.

.PARAMETER Target
Destination directory for the scanned workspace root.
Defaults to "$env:TEMP\repo-observatory-bench".

.PARAMETER RepoCount
Total number of Git repositories to generate (excluding the linked worktree).
Allowed range: 15..200. Default: 60.

.PARAMETER Force
Replace an existing non-empty workspace or remotes directory only if it carries
the exact ownership marker (.repo-observatory-bench).

.PARAMETER SkipStagger
Keep current timestamps instead of staggering repositories into 4 age buckets.

.EXAMPLE
.\scripts\create-windows-bench-workspace.ps1 -Target C:\ObsBench -RepoCount 60 -Force
#>

[CmdletBinding()]
param(
    [string]$Target = (Join-Path $env:TEMP 'repo-observatory-bench'),
    [ValidateRange(15, 200)]
    [int]$RepoCount = 60,
    [switch]$Force,
    [switch]$SkipStagger
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$MARKER_NAME = '.repo-observatory-bench'
$MARKER_TEXT = 'repo-observatory windows bench workspace (owner: create-windows-bench-workspace.ps1; v1)'
$GIT_NAME = 'Bench Developer'
$GIT_EMAIL = 'bench@example.com'
$UTF8_NO_BOM = New-Object System.Text.UTF8Encoding($false)

function Fail([string]$Message) {
    throw "create-windows-bench-workspace: $Message"
}

function ConvertTo-Win32Arg([string]$Arg) {
    if ($null -eq $Arg -or $Arg.Length -eq 0) {
        return '""'
    }
    if ($Arg -notmatch '[\s"]') {
        return $Arg
    }
    $sb = New-Object System.Text.StringBuilder
    [void]$sb.Append('"')
    $backslashes = 0
    for ($i = 0; $i -lt $Arg.Length; $i++) {
        $ch = $Arg[$i]
        if ($ch -eq '\') {
            $backslashes++
        } elseif ($ch -eq '"') {
            if ($backslashes -gt 0) {
                [void]$sb.Append('\', $backslashes * 2)
                $backslashes = 0
            }
            [void]$sb.Append('\"')
        } else {
            if ($backslashes -gt 0) {
                [void]$sb.Append('\', $backslashes)
                $backslashes = 0
            }
            [void]$sb.Append($ch)
        }
    }
    if ($backslashes -gt 0) {
        [void]$sb.Append('\', $backslashes * 2)
    }
    [void]$sb.Append('"')
    return $sb.ToString()
}

function ConvertTo-GitPath([string]$PathValue) {
    return ($PathValue -replace '\\', '/')
}

function Resolve-SafeTarget([string]$RawPath) {
    if ([string]::IsNullOrWhiteSpace($RawPath)) {
        Fail 'target path must not be empty'
    }
    if ($RawPath -match '[\x00-\x1F]') {
        Fail 'target path must not contain control characters'
    }
    $trimmed = $RawPath.Trim()
    while ($trimmed.Length -gt 3 -and ($trimmed.EndsWith('\') -or $trimmed.EndsWith('/'))) {
        $trimmed = $trimmed.Substring(0, $trimmed.Length - 1)
    }
    if ($trimmed -match '(^|[\\/])\.\.?([\\/]|$)') {
        Fail "refusing target with '.' or '..' path component: $RawPath"
    }
    $full = [System.IO.Path]::GetFullPath($trimmed)
    $root = [System.IO.Path]::GetPathRoot($full)
    if ([string]::IsNullOrEmpty($root) -or $full.TrimEnd('\') -ieq $root.TrimEnd('\')) {
        Fail "refusing drive or filesystem root as target: $full"
    }

    $parent = [System.IO.Path]::GetDirectoryName($full)
    if ([string]::IsNullOrEmpty($parent) -or -not (Test-Path -LiteralPath $parent -PathType Container)) {
        Fail "target parent must be an existing directory: $parent"
    }

    $forbidden = @()
    foreach ($candidate in @(
        $env:USERPROFILE,
        $env:SystemRoot,
        $env:ProgramFiles,
        ${env:ProgramFiles(x86)},
        $env:APPDATA,
        $env:LOCALAPPDATA,
        $env:TEMP
    )) {
        if (-not [string]::IsNullOrWhiteSpace($candidate)) {
            $forbidden += ([System.IO.Path]::GetFullPath($candidate)).TrimEnd('\')
        }
    }
    $normalizedFull = $full.TrimEnd('\')
    foreach ($blocked in $forbidden) {
        if ($normalizedFull -ieq $blocked) {
            Fail "refusing protected system or profile directory: $full"
        }
    }
    return $normalizedFull
}

function Test-ReparsePoint([string]$PathValue) {
    if (-not (Test-Path -LiteralPath $PathValue)) {
        return $false
    }
    $item = Get-Item -LiteralPath $PathValue -Force
    return (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0)
}

function Assert-SafeDirectorySlot([string]$PathValue, [string]$Label) {
    if (-not (Test-Path -LiteralPath $PathValue)) {
        return
    }
    if (Test-ReparsePoint $PathValue) {
        Fail "refusing $Label whose final component is a symlink or junction: $PathValue"
    }
    if (-not (Test-Path -LiteralPath $PathValue -PathType Container)) {
        Fail "refusing $Label that is not a directory: $PathValue"
    }
}

function Test-EmptyDirectory([string]$PathValue) {
    if (-not (Test-Path -LiteralPath $PathValue -PathType Container)) {
        return $true
    }
    $entries = @(Get-ChildItem -LiteralPath $PathValue -Force)
    return ($entries.Count -eq 0)
}

function Test-OwnershipMarker([string]$PathValue) {
    $markerPath = Join-Path $PathValue $MARKER_NAME
    if (-not (Test-Path -LiteralPath $markerPath -PathType Leaf)) {
        return $false
    }
    if (Test-ReparsePoint $markerPath) {
        return $false
    }
    $content = ([System.IO.File]::ReadAllText($markerPath, $UTF8_NO_BOM)).Trim()
    return ($content -ceq $MARKER_TEXT)
}

function Write-Utf8File([string]$PathValue, [string]$Content, [switch]$UseCrLf) {
    $parent = [System.IO.Path]::GetDirectoryName($PathValue)
    if (-not [string]::IsNullOrEmpty($parent) -and -not (Test-Path -LiteralPath $parent -PathType Container)) {
        [void][System.IO.Directory]::CreateDirectory($parent)
    }
    $normalized = $Content -replace "`r`n", "`n"
    if ($UseCrLf) {
        $normalized = $normalized -replace "`n", "`r`n"
    }
    [System.IO.File]::WriteAllText($PathValue, $normalized, $UTF8_NO_BOM)
}

function Format-GitTimestamp([datetime]$UtcTime) {
    return $UtcTime.ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ', [System.Globalization.CultureInfo]::InvariantCulture)
}

function Set-FileUtcTime([string]$PathValue, [datetime]$UtcTime) {
    if (-not (Test-Path -LiteralPath $PathValue -PathType Leaf)) {
        return
    }
    $attrs = [System.IO.File]::GetAttributes($PathValue)
    $wasReadOnly = (($attrs -band [System.IO.FileAttributes]::ReadOnly) -ne 0)
    if ($wasReadOnly) {
        [System.IO.File]::SetAttributes($PathValue, ($attrs -band (-bnot [System.IO.FileAttributes]::ReadOnly)))
    }
    try {
        [System.IO.File]::SetLastWriteTimeUtc($PathValue, $UtcTime)
    } finally {
        if ($wasReadOnly) {
            [System.IO.File]::SetAttributes($PathValue, $attrs)
        }
    }
}

function Set-RepoTimestamps(
    [string]$RepoPath,
    [datetime]$BucketUtc,
    [int]$WorkingTreeOffsetSeconds = 0
) {
    $workUtc = $BucketUtc.AddSeconds($WorkingTreeOffsetSeconds)
    $gitDir = Join-Path $RepoPath '.git'
    $gitDirPrefix = "$gitDir\"
    $gitObjectsPrefix = (Join-Path $gitDir 'objects') + '\'

    $allFiles = @(Get-ChildItem -LiteralPath $RepoPath -Recurse -File -Force -ErrorAction SilentlyContinue)
    foreach ($file in $allFiles) {
        # Skip immutable loose/pack objects (marked ReadOnly by Git for Windows and unused for activity dates).
        if ($file.FullName.StartsWith($gitObjectsPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
            continue
        }
        if ($file.FullName -ieq $gitDir -or $file.FullName.StartsWith($gitDirPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
            Set-FileUtcTime $file.FullName $BucketUtc
        } else {
            Set-FileUtcTime $file.FullName $workUtc
        }
    }

    if (Test-Path -LiteralPath $gitDir -PathType Container) {
        foreach ($meta in @('HEAD', 'index', 'FETCH_HEAD', 'ORIG_HEAD', 'MERGE_HEAD', 'packed-refs')) {
            Set-FileUtcTime (Join-Path $gitDir $meta) $BucketUtc
        }
    }
}

# Preflight Git executable
$gitCmd = Get-Command git -ErrorAction SilentlyContinue
if ($null -eq $gitCmd) {
    Fail 'git is required but was not found in PATH'
}
$GIT_EXE = $gitCmd.Source

# Validate paths before removing anything
$resolvedTarget = Resolve-SafeTarget $Target
$resolvedRemotes = "$resolvedTarget-remotes"
Assert-SafeDirectorySlot $resolvedTarget 'target'
Assert-SafeDirectorySlot $resolvedRemotes 'remotes'

$removeTarget = $false
$removeRemotes = $false

if (Test-Path -LiteralPath $resolvedTarget) {
    if (-not (Test-EmptyDirectory $resolvedTarget)) {
        if (-not $Force) {
            Fail "target is not empty: $resolvedTarget (use -Force only for an owned bench workspace)"
        }
        if (-not (Test-OwnershipMarker $resolvedTarget)) {
            Fail "refusing to replace non-empty target without its ownership marker: $resolvedTarget"
        }
        $removeTarget = $true
    }
}
if (Test-Path -LiteralPath $resolvedRemotes) {
    if (-not (Test-EmptyDirectory $resolvedRemotes)) {
        if (-not $Force) {
            Fail "remotes directory is not empty: $resolvedRemotes (use -Force only for an owned bench workspace)"
        }
        if (-not (Test-OwnershipMarker $resolvedRemotes)) {
            Fail "refusing to replace non-empty remotes directory without its ownership marker: $resolvedRemotes"
        }
        $removeRemotes = $true
    }
}

if ($removeTarget) {
    Remove-Item -LiteralPath $resolvedTarget -Recurse -Force
}
if ($removeRemotes) {
    Remove-Item -LiteralPath $resolvedRemotes -Recurse -Force
}

[void][System.IO.Directory]::CreateDirectory($resolvedTarget)
[void][System.IO.Directory]::CreateDirectory($resolvedRemotes)
Write-Utf8File (Join-Path $resolvedTarget $MARKER_NAME) "$MARKER_TEXT`n"
Write-Utf8File (Join-Path $resolvedRemotes $MARKER_NAME) "$MARKER_TEXT`n"

$supportDir = Join-Path $resolvedRemotes '.support'
$emptyTemplate = Join-Path $supportDir 'template'
$emptyHooks = Join-Path $supportDir 'hooks'
$stagingDir = Join-Path $supportDir 'staging'
$gitHome = Join-Path $supportDir 'home'
$emptyConfig = Join-Path $supportDir 'empty.gitconfig'

foreach ($dir in @($supportDir, $emptyTemplate, $emptyHooks, $stagingDir, $gitHome)) {
    [void][System.IO.Directory]::CreateDirectory($dir)
}
Write-Utf8File $emptyConfig ''

function Invoke-Git(
    [string[]]$GitArgs,
    [datetime]$CommitUtc = [datetime]::UtcNow,
    [string]$AutoCrlf = 'false',
    [switch]$AllowFailure
) {
    $baseArgs = @(
        '-c', "core.hooksPath=$(ConvertTo-GitPath $emptyHooks)",
        '-c', 'commit.gpgsign=false',
        '-c', 'tag.gpgsign=false',
        '-c', 'protocol.allow=never',
        '-c', 'protocol.file.allow=always',
        '-c', "core.autocrlf=$AutoCrlf"
    )
    $allArgs = @()
    $allArgs += $baseArgs
    $allArgs += $GitArgs

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $GIT_EXE
    $psi.Arguments = (($allArgs | ForEach-Object { ConvertTo-Win32Arg $_ }) -join ' ')
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true

    $ts = Format-GitTimestamp $CommitUtc
    $psi.EnvironmentVariables['HOME'] = $gitHome
    $psi.EnvironmentVariables['LC_ALL'] = 'C'
    $psi.EnvironmentVariables['LANG'] = 'C'
    $psi.EnvironmentVariables['TZ'] = 'UTC'
    $psi.EnvironmentVariables['GIT_CONFIG_GLOBAL'] = $emptyConfig
    $psi.EnvironmentVariables['GIT_CONFIG_SYSTEM'] = $emptyConfig
    $psi.EnvironmentVariables['GIT_CONFIG_NOSYSTEM'] = '1'
    $psi.EnvironmentVariables['GIT_ATTR_NOSYSTEM'] = '1'
    $psi.EnvironmentVariables['GIT_ALLOW_PROTOCOL'] = 'file'
    $psi.EnvironmentVariables['GIT_TERMINAL_PROMPT'] = '0'
    $psi.EnvironmentVariables['GIT_PAGER'] = 'cat'
    $psi.EnvironmentVariables['GIT_AUTHOR_NAME'] = $GIT_NAME
    $psi.EnvironmentVariables['GIT_AUTHOR_EMAIL'] = $GIT_EMAIL
    $psi.EnvironmentVariables['GIT_COMMITTER_NAME'] = $GIT_NAME
    $psi.EnvironmentVariables['GIT_COMMITTER_EMAIL'] = $GIT_EMAIL
    $psi.EnvironmentVariables['GIT_AUTHOR_DATE'] = $ts
    $psi.EnvironmentVariables['GIT_COMMITTER_DATE'] = $ts

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    [void]$proc.Start()
    $stderrTask = $proc.StandardError.ReadToEndAsync()
    $stdout = $proc.StandardOutput.ReadToEnd()
    $proc.WaitForExit()
    $stderr = $stderrTask.GetAwaiter().GetResult()
    $code = $proc.ExitCode
    $proc.Dispose()

    if ($code -ne 0 -and -not $AllowFailure) {
        Fail "git failed (exit $code): git $($GitArgs -join ' ')`n$stderr"
    }
    return [pscustomobject]@{
        ExitCode = $code
        StdOut   = $stdout
        StdErr   = $stderr
    }
}

function Invoke-GitAt(
    [string]$RepoPath,
    [string[]]$GitArgs,
    [datetime]$CommitUtc = [datetime]::UtcNow,
    [string]$AutoCrlf = 'false',
    [switch]$AllowFailure
) {
    $argsWithC = @('-C', $RepoPath) + $GitArgs
    return Invoke-Git -GitArgs $argsWithC -CommitUtc $CommitUtc -AutoCrlf $AutoCrlf -AllowFailure:$AllowFailure
}

function New-BenchRepo([string]$Name, [string]$Branch, [datetime]$CommitUtc) {
    $repoPath = Join-Path $resolvedTarget $Name
    [void](Invoke-Git -GitArgs @(
        '-c', "init.defaultBranch=$Branch",
        'init', '--quiet',
        "--template=$(ConvertTo-GitPath $emptyTemplate)",
        $repoPath
    ) -CommitUtc $CommitUtc)
    return $repoPath
}

function Commit-All([string]$RepoPath, [string]$Message, [datetime]$CommitUtc) {
    [void](Invoke-GitAt $RepoPath @('add', '-A') -CommitUtc $CommitUtc)
    [void](Invoke-GitAt $RepoPath @('commit', '--quiet', '--no-verify', '-m', $Message) -CommitUtc $CommitUtc)
}

function Publish-Initial([string]$Name, [string]$Branch, [datetime]$CommitUtc) {
    $repoPath = Join-Path $resolvedTarget $Name
    $remotePath = Join-Path $resolvedRemotes "$Name.git"
    [void](Invoke-Git -GitArgs @(
        '-c', "init.defaultBranch=$Branch",
        'init', '--quiet', '--bare',
        "--template=$(ConvertTo-GitPath $emptyTemplate)",
        $remotePath
    ) -CommitUtc $CommitUtc)
    [void](Invoke-GitAt $repoPath @('remote', 'add', 'origin', (ConvertTo-GitPath $remotePath)) -CommitUtc $CommitUtc)
    [void](Invoke-GitAt $repoPath @('push', '--quiet', '--set-upstream', 'origin', $Branch) -CommitUtc $CommitUtc)
    [void](Invoke-GitAt $repoPath @('fetch', '--quiet', 'origin') -CommitUtc $CommitUtc)
    return $remotePath
}

# Compute bucket timestamps
$nowUtc = [datetime]::UtcNow
$bucketTimes = @{
    'recent-5m'   = $(if ($SkipStagger) { $nowUtc } else { $nowUtc.AddMinutes(-5) })
    'today-2h'    = $(if ($SkipStagger) { $nowUtc } else { $nowUtc.AddHours(-2) })
    'this-week-2d' = $(if ($SkipStagger) { $nowUtc } else { $nowUtc.AddDays(-2) })
    'older-18d'   = $(if ($SkipStagger) { $nowUtc } else { $nowUtc.AddDays(-18) })
}

$manifestRepos = New-Object System.Collections.ArrayList

function Add-ManifestEntry(
    [string]$Name,
    [string]$Category,
    [string]$Bucket,
    [bool]$ExpectedDirty,
    [int]$ExpectedAhead,
    [int]$ExpectedBehind,
    [bool]$ExpectedConflicts,
    [bool]$CrlfStaleStat,
    [string]$RemotePath
) {
    [void]$manifestRepos.Add([ordered]@{
        name              = $Name
        category          = $Category
        bucket            = $Bucket
        bucketUtc         = (Format-GitTimestamp $bucketTimes[$Bucket])
        expectedDirty     = $ExpectedDirty
        expectedAhead     = $ExpectedAhead
        expectedBehind    = $ExpectedBehind
        expectedConflicts = $ExpectedConflicts
        crlfStaleStat     = $CrlfStaleStat
        remotePath        = $RemotePath
    })
}

Write-Host "Building Repo Observatory Windows benchmark workspace ($RepoCount repos)..."

# ---------------------------------------------------------------------------
# 1. Six showcase repositories (rich Git states)
# ---------------------------------------------------------------------------

# 1.1 shared-core (clean, AGENTS.md, submodule upstream)
$ts = $bucketTimes['today-2h']
$sharedCore = New-BenchRepo 'shared-core' 'main' $ts
Write-Utf8File (Join-Path $sharedCore 'AGENTS.md') "# shared-core -- agent notes`n`n- Keep shared tokens backwards-compatible.`n"
Write-Utf8File (Join-Path $sharedCore 'schema.ts') "export const CORE_SCHEMA_VERSION = 1;`n"
Commit-All $sharedCore 'feat(core): initial shared schema' $ts
$sharedCoreRemote = Publish-Initial 'shared-core' 'main' $ts

# 1.2 aurora-api (ahead 2, AGENTS.md, submodule behind root HEAD, merged + [gone] branches)
$ts = $bucketTimes['recent-5m']
$aurora = New-BenchRepo 'aurora-api' 'main' $ts
Write-Utf8File (Join-Path $aurora 'health.ts') "export function health() {`n  return { status: 'ok' };`n}`n"
Commit-All $aurora 'chore: scaffold aurora api' $ts
$auroraRemote = Publish-Initial 'aurora-api' 'main' $ts
[void](Invoke-GitAt $aurora @('submodule', 'add', '--quiet', '../shared-core.git', 'libs/shared-core') -CommitUtc $ts)
Commit-All $aurora 'chore(submodules): pin shared-core module' $ts
# Advance shared-core root HEAD by 1 commit so aurora-api surfaces submodule divergence
Write-Utf8File (Join-Path $sharedCore 'schema.ts') "export const CORE_SCHEMA_VERSION = 2;`n"
Commit-All $sharedCore 'feat(core): bump schema to v2' $bucketTimes['today-2h']
[void](Invoke-GitAt $aurora @('checkout', '--quiet', '-b', 'feature/legacy-metrics') -CommitUtc $ts)
Write-Utf8File (Join-Path $aurora 'metrics.ts') "export const metricsEnabled = true;`n"
Commit-All $aurora 'feat(metrics): initial counter' $ts
[void](Invoke-GitAt $aurora @('push', '--quiet', '--set-upstream', 'origin', 'feature/legacy-metrics') -CommitUtc $ts)
[void](Invoke-GitAt $aurora @('checkout', '--quiet', 'main') -CommitUtc $ts)
[void](Invoke-GitAt $aurora @('push', '--quiet', 'origin', '--delete', 'feature/legacy-metrics') -CommitUtc $ts)
[void](Invoke-GitAt $aurora @('fetch', '--quiet', '--prune', 'origin') -CommitUtc $ts)
Write-Utf8File (Join-Path $aurora 'health.ts') "const startedAt = Date.now();`n`nexport function health() {`n  return { status: 'ok', version: '0.9.0', uptimeMs: Date.now() - startedAt };`n}`n"
Commit-All $aurora 'feat(health): report version' $ts
[void](Invoke-GitAt $aurora @('branch', 'agent/health-version', 'main') -CommitUtc $ts)
Write-Utf8File (Join-Path $aurora 'AGENTS.md') "# aurora-api -- agent notes`n`n- Keep health routes in health.ts.`n"
Commit-All $aurora 'docs: add agent notes' $ts
Set-RepoTimestamps $sharedCore $bucketTimes['today-2h']
Set-RepoTimestamps $aurora $ts
Add-ManifestEntry 'shared-core' 'showcase' 'today-2h' $false 1 0 $false $false $sharedCoreRemote
Add-ManifestEntry 'aurora-api' 'showcase' 'recent-5m' $false 3 0 $false $false $auroraRemote

# 1.3 pulse-web (staged + unstaged + untracked)
$ts = $bucketTimes['recent-5m']
$pulse = New-BenchRepo 'pulse-web' 'main' $ts
Write-Utf8File (Join-Path $pulse 'src\app.ts') "export function formatCount(value: number): string {`n  return new Intl.NumberFormat('en', { notation: 'compact' }).format(value);`n}`n"
Commit-All $pulse 'feat: render pulse highlights' $ts
$pulseRemote = Publish-Initial 'pulse-web' 'main' $ts
$pulseStage1 = @'
export function formatCount(value: number): string {
  return new Intl.NumberFormat('en', { notation: 'compact' }).format(value);
}

export function formatDuration(seconds: number): string {
  return seconds < 60 ? `${seconds}s` : `${Math.round(seconds / 60)}m`;
}
'@
$pulseStage1 = $pulseStage1 + "`n"
$pulseStage2Extra = @'

export const highlights = ['Active sessions', 'Median latency', 'Error budget'];
'@
$pulseStage2 = $pulseStage1 + $pulseStage2Extra + "`n"
Write-Utf8File (Join-Path $pulse 'src\app.ts') $pulseStage1
[void](Invoke-GitAt $pulse @('add', 'src/app.ts') -CommitUtc $ts)
Write-Utf8File (Join-Path $pulse 'src\app.ts') $pulseStage2
Write-Utf8File (Join-Path $pulse 'src\clock.ts') "export function nowIso(): string {`n  return new Date().toISOString();`n}`n"
Set-RepoTimestamps $pulse $ts
Add-ManifestEntry 'pulse-web' 'showcase' 'recent-5m' $true 0 0 $false $false $pulseRemote

# 1.4 conflict-sandbox (real unresolved merge conflict)
$ts = $bucketTimes['today-2h']
$conflict = New-BenchRepo 'conflict-sandbox' 'main' $ts
Write-Utf8File (Join-Path $conflict 'src\config.ts') "export const config = {`n  requestTimeoutMs: 2500,`n  retryLimit: 2`n};`n"
Commit-All $conflict 'chore: scaffold conflict sandbox' $ts
$conflictRemote = Publish-Initial 'conflict-sandbox' 'main' $ts
[void](Invoke-GitAt $conflict @('checkout', '--quiet', '-b', 'feature/timeouts') -CommitUtc $ts)
Write-Utf8File (Join-Path $conflict 'src\config.ts') "export const config = {`n  requestTimeoutMs: 8000,`n  retryLimit: 4`n};`n"
Commit-All $conflict 'feat(config): raise timeout' $ts
[void](Invoke-GitAt $conflict @('checkout', '--quiet', 'main') -CommitUtc $ts)
Write-Utf8File (Join-Path $conflict 'src\config.ts') "export const config = {`n  requestTimeoutMs: 3000,`n  retryLimit: 3`n};`n"
Commit-All $conflict 'fix(config): tune edge timeout' $ts
[void](Invoke-GitAt $conflict @('push', '--quiet', 'origin', 'main') -CommitUtc $ts)
$mergeResult = Invoke-GitAt $conflict @('merge', '--quiet', '--no-edit', 'feature/timeouts') -CommitUtc $ts -AllowFailure
if ($mergeResult.ExitCode -eq 0) {
    Fail 'conflict-sandbox: expected merge conflict did not occur'
}
Set-RepoTimestamps $conflict $ts
Add-ManifestEntry 'conflict-sandbox' 'showcase' 'today-2h' $true 0 0 $true $false $conflictRemote

# 1.5 atlas-cli (Rust repo + dirty linked worktree)
$ts = $bucketTimes['today-2h']
$atlas = New-BenchRepo 'atlas-cli' 'main' $ts
Write-Utf8File (Join-Path $atlas 'Cargo.toml') "[package]`nname = `"atlas-cli`"`nversion = `"0.1.0`"`nedition = `"2021`"`n"
Write-Utf8File (Join-Path $atlas 'src\main.rs') "fn main() {`n    println!(`"hello, world`");`n}`n"
Commit-All $atlas 'feat: add atlas greeting' $ts
$atlasRemote = Publish-Initial 'atlas-cli' 'main' $ts
$atlasWt = Join-Path $resolvedTarget 'atlas-cli-wt'
[void](Invoke-GitAt $atlas @('worktree', 'add', '--quiet', '-b', 'agent/streaming-json', (ConvertTo-GitPath $atlasWt), 'main') -CommitUtc $ts)
Write-Utf8File (Join-Path $atlasWt 'src\main.rs') "fn main() {`n    let name = std::env::args().nth(1).unwrap_or_else(|| `"world`".to_string());`n    println!(`"hello, {name}`");`n}`n"
Set-RepoTimestamps $atlas $ts
Set-RepoTimestamps $atlasWt $bucketTimes['recent-5m']
Add-ManifestEntry 'atlas-cli' 'showcase' 'today-2h' $false 0 0 $false $false $atlasRemote
Add-ManifestEntry 'atlas-cli-wt' 'worktree' 'recent-5m' $true 0 0 $false $false $atlasRemote

# 1.6 beacon-worker (clean, behind 3 of origin/main)
$ts = $bucketTimes['this-week-2d']
$beacon = New-BenchRepo 'beacon-worker' 'main' $ts
Write-Utf8File (Join-Path $beacon 'src\worker.ts') "export interface Job {`n  id: string;`n  attempts: number;`n}`n"
Commit-All $beacon 'feat: add beacon worker' $ts
$beaconRemote = Publish-Initial 'beacon-worker' 'main' $ts
$beaconClone = Join-Path $stagingDir 'beacon-worker'
[void](Invoke-Git -GitArgs @('clone', '--quiet', "--template=$(ConvertTo-GitPath $emptyTemplate)", (ConvertTo-GitPath $beaconRemote), $beaconClone) -CommitUtc $ts)
for ($step = 1; $step -le 3; $step++) {
    Write-Utf8File (Join-Path $beaconClone "src\step$step.ts") "export const STEP_$step = $step;`n"
    Commit-All $beaconClone "feat(queue): add pipeline step $step" $ts
}
[void](Invoke-GitAt $beaconClone @('push', '--quiet', 'origin', 'main') -CommitUtc $ts)
Remove-Item -LiteralPath $beaconClone -Recurse -Force
[void](Invoke-GitAt $beacon @('fetch', '--quiet', 'origin') -CommitUtc $ts)
Set-RepoTimestamps $beacon $ts
Add-ManifestEntry 'beacon-worker' 'showcase' 'this-week-2d' $false 0 3 $false $false $beaconRemote

# ---------------------------------------------------------------------------
# 2. Seven CRLF / core.autocrlf regression repositories
# ---------------------------------------------------------------------------

$changelogLines = New-Object System.Collections.ArrayList
[void]$changelogLines.Add('# Changelog')
[void]$changelogLines.Add('')
for ($l = 1; $l -le 60; $l++) {
    [void]$changelogLines.Add("- Release note item $l for Windows EOL verification")
}
$changelogBody = ($changelogLines -join "`n") + "`n"

for ($i = 1; $i -le 6; $i++) {
    $name = ('crlf-service-{0:D2}' -f $i)
    $bucket = $(if ($i -le 2) { 'today-2h' } elseif ($i -le 4) { 'this-week-2d' } else { 'older-18d' })
    $ts = $bucketTimes[$bucket]

    $repoPath = New-BenchRepo $name 'main' $ts
    Write-Utf8File (Join-Path $repoPath 'CHANGELOG.md') $changelogBody
    Write-Utf8File (Join-Path $repoPath 'package.json') "{`n  `"name`": `"$name`",`n  `"version`": `"1.0.0`",`n  `"private`": true`n}`n"
    Write-Utf8File (Join-Path $repoPath 'src\service.ts') "export interface ServiceConfig {`n  name: string;`n  retries: number;`n}`n`nexport const defaultConfig: ServiceConfig = {`n  name: '$name',`n  retries: 3`n};`n"
    Commit-All $repoPath 'chore: initial LF commit for CRLF checkout test' $ts
    $remotePath = Publish-Initial $name 'main' $ts

    # Simulate an authentic Windows checkout under core.autocrlf=true
    Remove-Item -LiteralPath (Join-Path $repoPath 'CHANGELOG.md') -Force
    Remove-Item -LiteralPath (Join-Path $repoPath 'package.json') -Force
    Remove-Item -LiteralPath (Join-Path $repoPath 'src\service.ts') -Force
    [void](Invoke-GitAt $repoPath @('checkout', '--', '.') -CommitUtc $ts -AutoCrlf 'true')

    # Shift working-tree mtimes by +60s so .git/index stat-cache is stale
    Set-RepoTimestamps $repoPath $ts -WorkingTreeOffsetSeconds 60
    Add-ManifestEntry $name 'crlf-host-autocrlf' $bucket $false 0 0 $false $true $remotePath
}

# Local core.autocrlf=false override with LF working files and stale stat-cache
$ts = $bucketTimes['this-week-2d']
$overrideRepo = New-BenchRepo 'crlf-local-override' 'main' $ts
[void](Invoke-GitAt $overrideRepo @('config', 'core.autocrlf', 'false') -CommitUtc $ts)
Write-Utf8File (Join-Path $overrideRepo 'CHANGELOG.md') $changelogBody
Write-Utf8File (Join-Path $overrideRepo 'src\script.sh') "#!/bin/sh`necho `"strict LF file`"`n"
Commit-All $overrideRepo 'chore: enforce local LF override' $ts
$overrideRemote = Publish-Initial 'crlf-local-override' 'main' $ts
Set-RepoTimestamps $overrideRepo $ts -WorkingTreeOffsetSeconds 60
Add-ManifestEntry 'crlf-local-override' 'crlf-local-override' 'this-week-2d' $false 0 0 $false $true $overrideRemote

# ---------------------------------------------------------------------------
# 3. Remaining bulk repositories up to $RepoCount
# ---------------------------------------------------------------------------

$createdFixed = 13 # 6 showcase + 7 CRLF repos
$bulkCount = $RepoCount - $createdFixed

$langTemplates = @(
    @{ Ext = 'ts';   File = 'src\index.ts';    Body = "export function greet(name: string): string {`n  return 'hello, ' + name;`n}`n" },
    @{ Ext = 'rs';   File = 'src\lib.rs';      Body = "pub fn add(left: usize, right: usize) -> usize {`n    left + right`n}`n" },
    @{ Ext = 'java'; File = 'src\Main.java';   Body = "public final class Main {`n    public static String status() {`n        return `"ok`";`n    }`n}`n" },
    @{ Ext = 'py';   File = 'src\worker.py';   Body = "def compute_ratio(done: int, total: int) -> float:`n    return 0.0 if total <= 0 else done / total`n" },
    @{ Ext = 'go';   File = 'cmd\main.go';     Body = "package main`n`nfunc version() string {`n    return `"0.9.0`"`n}`n" },
    @{ Ext = 'sql';  File = 'sql\schema.sql';  Body = "CREATE TABLE events (`n  id BIGINT PRIMARY KEY,`n  created_at TIMESTAMP NOT NULL`n);`n" },
    @{ Ext = 'css';  File = 'styles\app.css';  Body = ":root {`n  --surface: #ffffff;`n  --ink: #111318;`n}`n" },
    @{ Ext = 'yml';  File = 'ci\pipeline.yml'; Body = "name: verify`non: [push]`njobs:`n  check:`n    runs-on: ubuntu-latest`n" }
)

for ($k = 1; $k -le $bulkCount; $k++) {
    $name = ('service-{0:D2}' -f $k)
    $mod = $k % 20
    if ($mod -lt 2) {
        $bucket = 'recent-5m'
    } elseif ($mod -lt 6) {
        $bucket = 'today-2h'
    } elseif ($mod -lt 13) {
        $bucket = 'this-week-2d'
    } else {
        $bucket = 'older-18d'
    }
    $ts = $bucketTimes[$bucket]
    $tpl = $langTemplates[($k - 1) % $langTemplates.Count]

    $repoPath = New-BenchRepo $name 'main' $ts
    Write-Utf8File (Join-Path $repoPath 'README.md') "# $name`n`nSynthetic benchmark repository ($($tpl.Ext)).`n"
    Write-Utf8File (Join-Path $repoPath $tpl.File) $tpl.Body
    Commit-All $repoPath "chore: scaffold $name" $ts
    $remotePath = Publish-Initial $name 'main' $ts

    $isDirty = $false
    $ahead = 0

    if (($k % 9) -eq 0) {
        # Dirty unstaged + untracked
        Write-Utf8File (Join-Path $repoPath 'README.md') "# $name`n`nSynthetic benchmark repository ($($tpl.Ext)).`n`nPending local edit.`n"
        Write-Utf8File (Join-Path $repoPath 'notes.md') "Temporary draft notes for $name.`n"
        $isDirty = $true
    } elseif (($k % 13) -eq 0) {
        # Ahead 1 commit
        Write-Utf8File (Join-Path $repoPath 'CHANGELOG.md') "## Unreleased`n`n- Local improvement on $name`n"
        Commit-All $repoPath "feat($name): local unpushed commit" $ts
        $ahead = 1
    } elseif (($k % 17) -eq 0) {
        # Active agent feature branch with unstaged edit
        [void](Invoke-GitAt $repoPath @('checkout', '--quiet', '-b', "agent/task-$k") -CommitUtc $ts)
        Write-Utf8File (Join-Path $repoPath 'README.md') "# $name`n`nAgent work-in-progress branch.`n"
        $isDirty = $true
    }

    Set-RepoTimestamps $repoPath $ts
    Add-ManifestEntry $name 'bulk' $bucket $isDirty $ahead 0 $false $false $remotePath
}

# ---------------------------------------------------------------------------
# 4. Non-Git top-level folders
# ---------------------------------------------------------------------------

Write-Utf8File (Join-Path $resolvedTarget 'sandbox-notes\notes.md') "# Sandbox notes`n`nScratch folder outside Git tracking.`n"
Write-Utf8File (Join-Path $resolvedTarget 'scratch-exports\report.json') "{ `"kind`": `"non-git-fixture`" }`n"

# ---------------------------------------------------------------------------
# 5. Write machine-readable manifest outside scanned root
# ---------------------------------------------------------------------------

$manifest = [ordered]@{
    schemaVersion  = 1
    generatedAtUtc = (Format-GitTimestamp $nowUtc)
    target         = $resolvedTarget
    remotes        = $resolvedRemotes
    repoCount      = $RepoCount
    linkedWorktrees = 1
    nonGitFolders  = @('sandbox-notes', 'scratch-exports')
    buckets        = [ordered]@{
        'recent-5m'    = (Format-GitTimestamp $bucketTimes['recent-5m'])
        'today-2h'     = (Format-GitTimestamp $bucketTimes['today-2h'])
        'this-week-2d' = (Format-GitTimestamp $bucketTimes['this-week-2d'])
        'older-18d'    = (Format-GitTimestamp $bucketTimes['older-18d'])
    }
    repositories   = $manifestRepos
}

$manifestPath = Join-Path $supportDir 'manifest.json'
Write-Utf8File $manifestPath ($manifest | ConvertTo-Json -Depth 6)

Write-Host ''
Write-Host 'Windows benchmark workspace ready.'
Write-Host "  scan root:  $resolvedTarget"
Write-Host "  remotes:    $resolvedRemotes (outside scan root)"
Write-Host "  manifest:   $manifestPath"
Write-Host "  git repos:  $RepoCount (+ 1 linked worktree: atlas-cli-wt)"
Write-Host '  non-git:    sandbox-notes, scratch-exports'
Write-Host '  crlf tests: crlf-service-01..06 (stale stat + CRLF), crlf-local-override'
Write-Host ''
Write-Host 'Open Repo Observatory and select the scan root above.'
