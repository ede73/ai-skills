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
  .\install.ps1 codex           Install for Codex
  .\install.ps1 gemini          Install for Gemini CLI
  .\install.ps1 gemini codex    Install for both
  .\install.ps1 all             Install for both
'@ | Write-Output
}

if (-not $Agents -or $Agents.Count -eq 0) {
    Show-Usage
    exit 0
}

$selected = [System.Collections.Generic.List[string]]::new()
foreach ($agent in $Agents) {
    switch ($agent.ToLowerInvariant()) {
        'codex' { if (-not $selected.Contains('codex')) { $selected.Add('codex') } }
        'gemini' { if (-not $selected.Contains('gemini')) { $selected.Add('gemini') } }
        'all' {
            if (-not $selected.Contains('codex')) { $selected.Add('codex') }
            if (-not $selected.Contains('gemini')) { $selected.Add('gemini') }
        }
        { $_ -in @('-h', '--help', 'help') } { Show-Usage; exit 0 }
        default {
            Write-Error "Unknown agent: $agent"
            Show-Usage
            exit 2
        }
    }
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
    if ($agentName -eq 'codex') {
        return (Join-Path $HOME '.agents/skills')
    }
    return (Join-Path $HOME '.gemini/skills')
}

function Get-LinkTarget([IO.FileSystemInfo] $item) {
    $target = [string]$item.Target
    if (-not [IO.Path]::IsPathRooted($target)) {
        $target = Join-Path $item.Parent.FullName $target
    }
    return [IO.Path]::GetFullPath($target).TrimEnd([char[]]@('\', '/'))
}

# Check all destinations before making changes, so conflicts do not leave a
# partially installed set of skills.
foreach ($agent in $selected) {
    $root = Get-AgentRoot $agent
    foreach ($sourceItem in $skillSources) {
        $dest = Join-Path $root $sourceItem.Name
        $item = Get-Item -LiteralPath $dest -Force -ErrorAction SilentlyContinue
        if ($null -eq $item) { continue }
        if ($item.LinkType) {
            $current = Get-LinkTarget $item
            $expected = [IO.Path]::GetFullPath($sourceItem.FullName).TrimEnd([char[]]@('\', '/'))
            if ($current -ne $expected) {
                throw "Refusing to replace existing link: $dest -> $current"
            }
        } else {
            throw "Refusing to replace existing path: $dest"
        }
    }
}

foreach ($agent in $selected) {
    $root = Get-AgentRoot $agent
    New-Item -ItemType Directory -Path $root -Force | Out-Null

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
            Write-Output "Already linked: $dest -> $($sourceItem.FullName)"
        } else {
            New-Item -ItemType Junction -Path $dest -Target $sourceItem.FullName | Out-Null
            Write-Output "Linked: $dest -> $($sourceItem.FullName)"
        }
    }
}
