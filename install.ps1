param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $Agents
)

$ErrorActionPreference = 'Stop'

function Show-Usage {
    @'
Install skills from this ai-skills checkout using per-skill links.

Usage:
  .\install.ps1                 Show this help
  .\install.ps1 codex           Install for Codex (~/.agents/skills)
  .\install.ps1 gemini          Install for Gemini CLI (~/.agents/skills)
  .\install.ps1 claude          Install for Claude (~/.claude/skills)
  .\install.ps1 antigravity     Install for Antigravity (~/.gemini/antigravity/skills)
  .\install.ps1 gemini codex    Install for multiple agents
  .\install.ps1 codex --replace-existing-guidance
                                 Back up and replace unmanaged global instructions
  .\install.ps1 all             Install for all supported agents
'@ | Write-Output
}

if (-not $Agents -or $Agents.Count -eq 0) {
    Show-Usage
    exit 0
}

$selected = [System.Collections.Generic.List[string]]::new()
$replaceExistingGuidance = $false
foreach ($agent in $Agents) {
    switch ($agent.ToLowerInvariant()) {
        '--replace-existing-guidance' { $replaceExistingGuidance = $true }
        'codex' { if (-not $selected.Contains('codex')) { $selected.Add('codex') } }
        'gemini' { if (-not $selected.Contains('gemini')) { $selected.Add('gemini') } }
        'claude' { if (-not $selected.Contains('claude')) { $selected.Add('claude') } }
        { $_ -in @('antigravity', 'agy') } { if (-not $selected.Contains('antigravity')) { $selected.Add('antigravity') } }
        'all' {
            foreach ($p in @('codex', 'gemini', 'claude', 'antigravity')) {
                if (-not $selected.Contains($p)) { $selected.Add($p) }
            }
        }
        { $_ -in @('-h', '--help', 'help') } { Show-Usage; exit 0 }
        default {
            Write-Error "Unknown agent: $agent"
            Show-Usage
            exit 2
        }
    }
}
if ($selected.Count -eq 0) {
    Show-Usage
    exit 2
}
if ($replaceExistingGuidance -and -not ($selected -contains 'codex' -or $selected -contains 'gemini')) {
    Write-Error '--replace-existing-guidance requires codex or gemini.'
    exit 2
}

$repoRoot = [IO.Path]::GetFullPath($PSScriptRoot)
$skillsRoot = Join-Path $repoRoot 'skills'
$skillSources = @(Get-ChildItem -LiteralPath $skillsRoot -Directory | Where-Object {
    Test-Path -LiteralPath (Join-Path $_.FullName 'SKILL.md')
})
if ($skillSources.Count -eq 0) {
    throw "No skill folders containing SKILL.md found in $skillsRoot"
}

function Get-AgentRoot([string] $agentName) {
    switch ($agentName) {
        'codex' { return (Join-Path $HOME '.agents/skills') }
        'gemini' { return (Join-Path $HOME '.agents/skills') }
        'claude' { return (Join-Path $HOME '.claude/skills') }
        'antigravity' { return (Join-Path $HOME '.gemini/antigravity/skills') }
        default { throw "Unsupported agent: $agentName" }
    }
}

function Get-LinkTarget([IO.FileSystemInfo] $item) {
    $target = [string]$item.Target
    if (-not $target) { return '' }
    if (-not [IO.Path]::IsPathRooted($target)) {
        $parentDir = if ($item -is [IO.DirectoryInfo]) { $item.Parent.FullName } else { $item.Directory.FullName }
        $target = Join-Path $parentDir $target
    }
    return [IO.Path]::GetFullPath($target).TrimEnd([char[]]@('\', '/'))
}

$linked = 0
$skipped = 0
$backedUp = 0
$backupRoot = Join-Path $HOME ".agent-skill-install-backups/$(Get-Date -Format 'yyyyMMdd-HHmmss')-$PID"

foreach ($agent in $selected) {
    $root = Get-AgentRoot $agent
    New-Item -ItemType Directory -Path $root -Force | Out-Null

    # Gemini also discovers ~/.agents/skills. Remove or archive matching entries
    # from its legacy ~/.gemini/skills root so the same skills are not found twice.
    if ($agent -eq 'gemini') {
        $legacyRoot = Join-Path $HOME '.gemini/skills'
        foreach ($sourceItem in $skillSources) {
            $legacyDest = Join-Path $legacyRoot $sourceItem.Name
            $legacy = Get-Item -LiteralPath $legacyDest -Force -ErrorAction SilentlyContinue
            if ($null -eq $legacy) { continue }
            if ($legacy.LinkType) {
                $legacyTarget = Get-LinkTarget $legacy
                $expected = [IO.Path]::GetFullPath($sourceItem.FullName).TrimEnd([char[]]@('\', '/'))
                if ($legacyTarget -eq $expected) {
                    Remove-Item -LiteralPath $legacyDest
                    Write-Output "Removed duplicate Gemini link: $legacyDest"
                    continue
                }
            } elseif ((Test-Path -LiteralPath $legacyDest -PathType Container) -and (Test-Path -LiteralPath (Join-Path $legacyDest '.git'))) {
                Write-Warning "Skipped existing Gemini Git checkout (left unchanged): $legacyDest"
                $skipped++
                continue
            }
            $backupPath = Join-Path $backupRoot "gemini-legacy/$($sourceItem.Name)"
            New-Item -ItemType Directory -Path (Split-Path -Parent $backupPath) -Force | Out-Null
            Move-Item -LiteralPath $legacyDest -Destination $backupPath
            Write-Output "Backed up legacy Gemini path: $legacyDest -> $backupPath"
            $backedUp++
        }
    }

    # Migrate the old Codex collection link, but only when it targets this
    # checkout's skills directory.
    if ($agent -eq 'codex') {
        $legacy = Get-Item -LiteralPath (Join-Path $root 'ai-skills') -Force -ErrorAction SilentlyContinue
        if ($legacy -and $legacy.LinkType) {
            $legacyTarget = Get-LinkTarget $legacy
            $expectedSkillsRoot = [IO.Path]::GetFullPath($skillsRoot).TrimEnd([char[]]@('\', '/'))
            if ($legacyTarget -eq $expectedSkillsRoot) {
                Remove-Item -LiteralPath $legacy.FullName
                Write-Output "Removed old collection link: $($legacy.FullName)"
            }
        }
    }

    foreach ($sourceItem in $skillSources) {
        $dest = Join-Path $root $sourceItem.Name
        $item = Get-Item -LiteralPath $dest -Force -ErrorAction SilentlyContinue
        if ($item) {
            if ($item.LinkType) {
                $current = Get-LinkTarget $item
                $expected = [IO.Path]::GetFullPath($sourceItem.FullName).TrimEnd([char[]]@('\', '/'))
                if ($current -eq $expected) {
                    Write-Output "Already linked: $dest -> $($sourceItem.FullName)"
                } else {
                    $backupPath = Join-Path (Join-Path $backupRoot $agent) "$($sourceItem.Name).link-target.txt"
                    New-Item -ItemType Directory -Path (Split-Path -Parent $backupPath) -Force | Out-Null
                    Set-Content -LiteralPath $backupPath -Value $current -Encoding UTF8
                    if ($item -is [IO.DirectoryInfo]) {
                        [IO.Directory]::Delete($dest)
                    } else {
                        Remove-Item -LiteralPath $dest -Force
                    }
                    Write-Output "Backed up existing link target: $dest -> $backupPath"
                    New-Item -ItemType Junction -Path $dest -Target $sourceItem.FullName | Out-Null
                    Write-Output "Linked: $dest -> $($sourceItem.FullName)"
                    $backedUp++
                    $linked++
                }
            } else {
                if ((Test-Path -LiteralPath $dest -PathType Container) -and (Test-Path -LiteralPath (Join-Path $dest '.git'))) {
                    Write-Warning "Skipped existing Git checkout (left unchanged): $dest"
                    $skipped++
                } else {
                    $backupPath = Join-Path (Join-Path $backupRoot $agent) $sourceItem.Name
                    New-Item -ItemType Directory -Path (Split-Path -Parent $backupPath) -Force | Out-Null
                    Move-Item -LiteralPath $dest -Destination $backupPath
                    Write-Output "Backed up existing path: $dest -> $backupPath"
                    New-Item -ItemType Junction -Path $dest -Target $sourceItem.FullName | Out-Null
                    Write-Output "Linked: $dest -> $($sourceItem.FullName)"
                    $backedUp++
                    $linked++
                }
            }
        } else {
            New-Item -ItemType Junction -Path $dest -Target $sourceItem.FullName | Out-Null
            Write-Output "Linked: $dest -> $($sourceItem.FullName)"
            $linked++
        }
    }
}

$guidanceAgents = @($selected | Where-Object { $_ -in @('codex', 'gemini') })
if ($guidanceAgents.Count -gt 0) {
    $guidanceArgs = @($guidanceAgents)
    if ($replaceExistingGuidance) { $guidanceArgs += '--replace-existing-guidance' }
    & (Join-Path $PSScriptRoot 'scripts/install-agent-guidance.ps1') @guidanceArgs
}

Write-Output "Installation finished: $linked new link(s), $backedUp existing path(s) backed up, $skipped Git checkout(s) skipped."
if ($backedUp -gt 0) {
    Write-Output "Backups: $backupRoot"
}
