param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $Agents
)

$ErrorActionPreference = 'Stop'

function Show-Usage {
    @'
Render shared global instructions for Codex and Gemini CLI.

Usage:
  .\scripts\install-agent-guidance.ps1 codex
  .\scripts\install-agent-guidance.ps1 gemini
  .\scripts\install-agent-guidance.ps1 codex gemini
  .\scripts\install-agent-guidance.ps1 codex --replace-existing-guidance
'@ | Write-Output
}

if (-not $Agents -or $Agents.Count -eq 0) {
    Show-Usage
    exit 0
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$guidanceRoot = Join-Path $repoRoot 'agent-guidance'
$sharedFile = Join-Path $repoRoot 'AGENTS.md'
$localFile = Join-Path $repoRoot 'AGENTS.local.md'
$startMarker = '<!-- ai-skills:start -->'
$endMarker = '<!-- ai-skills:end -->'
if (-not (Test-Path -LiteralPath $sharedFile -PathType Leaf)) {
    throw "Shared guidance source not found: $sharedFile"
}

function Install-Context([string] $agent, [string] $outputPath, [string] $agentFile, [bool] $replaceExisting) {
    if (-not (Test-Path -LiteralPath $agentFile -PathType Leaf)) {
        throw "Agent guidance source not found: $agentFile"
    }

    $parent = Split-Path -Parent $outputPath
    New-Item -ItemType Directory -Path $parent -Force | Out-Null

    $parts = [System.Collections.Generic.List[string]]::new()
    $parts.Add($startMarker)
    $parts.Add([IO.File]::ReadAllText($sharedFile))
    $parts.Add('---')
    $parts.Add([IO.File]::ReadAllText($agentFile))
    $parts.Add("## Detailed guidance references`n`n- Android emulator testing: $(Join-Path $repoRoot 'skills/android-testing/SKILL.md')`n- Kotlin Multiplatform testing: $(Join-Path $repoRoot 'skills/kotlin-multiplatform-testing/SKILL.md')`n- iOS simulator testing: $(Join-Path $repoRoot 'skills/ios-testing/SKILL.md')`n- Personal data safety: $(Join-Path $repoRoot 'skills/personal-data-safety/SKILL.md')`n- Shared device coordination: $(Join-Path $repoRoot 'skills/resource-coordinator/SKILL.md')")
    if (Test-Path -LiteralPath $localFile -PathType Leaf) {
        $parts.Add("---`n`n# [LOCAL OVERRIDE] Machine-specific guidance (not tracked by Git)`n")
        $parts.Add([IO.File]::ReadAllText($localFile))
    }
    $parts.Add($endMarker)
    $managed = $parts -join "`n`n"

    $tempPath = Join-Path $parent ".ai-skills-guidance.$PID.tmp"
    $encoding = [System.Text.UTF8Encoding]::new($false)
    if (Test-Path -LiteralPath $outputPath -PathType Leaf) {
        $existing = [IO.File]::ReadAllText($outputPath)
        if ($replaceExisting) {
            $backupPath = "$outputPath.pre-ai-skills.$(Get-Date -Format 'yyyyMMdd-HHmmss')-$PID"
            [IO.File]::Copy($outputPath, $backupPath, $false)
            $updated = $managed
            Write-Output "Backed up existing global instructions: $backupPath"
        } else {
            $startPattern = '(?m)^' + [regex]::Escape($startMarker) + '$'
            $endPattern = '(?m)^' + [regex]::Escape($endMarker) + '$'
            $startCount = ([regex]::Matches($existing, $startPattern)).Count
            $endCount = ([regex]::Matches($existing, $endPattern)).Count
            if ($startCount -eq 0 -and $endCount -eq 0) {
                $updated = "$managed`n`n$existing"
            } elseif ($startCount -eq 1 -and $endCount -eq 1) {
                $startIndex = $existing.IndexOf($startMarker, [StringComparison]::Ordinal)
                $endIndex = $existing.IndexOf($endMarker, $startIndex, [StringComparison]::Ordinal)
                if ($endIndex -lt $startIndex) {
                    throw "Guidance markers are out of order; refusing to overwrite: $outputPath"
                }
                $afterEnd = $endIndex + $endMarker.Length
                $updated = $existing.Substring(0, $startIndex) + $managed + $existing.Substring($afterEnd)
            } else {
                throw "Incomplete or duplicate guidance markers; refusing to overwrite: $outputPath"
            }
        }
    } else {
        $updated = $managed
    }
    [IO.File]::WriteAllText($tempPath, $updated, $encoding)
    Move-Item -LiteralPath $tempPath -Destination $outputPath -Force
    Write-Output "Installed $agent global instructions: $outputPath"
}

$replaceExistingGuidance = $false
$selectedAgents = [System.Collections.Generic.List[string]]::new()
$seen = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($agent in $Agents) {
    if ($agent -ieq '--replace-existing-guidance') {
        $replaceExistingGuidance = $true
        continue
    }
    if (-not $seen.Add($agent)) { continue }
    $selectedAgents.Add($agent)
}
if ($selectedAgents.Count -eq 0) {
    Show-Usage
    exit 2
}

foreach ($agent in $selectedAgents) {
    switch ($agent.ToLowerInvariant()) {
        'codex' {
            $codexHome = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $HOME '.codex' }
            Install-Context 'codex' (Join-Path $codexHome 'AGENTS.md') (Join-Path $guidanceRoot 'codex.md') $replaceExistingGuidance
        }
        'gemini' {
            $geminiHome = if ($env:GEMINI_HOME) { $env:GEMINI_HOME } else { Join-Path $HOME '.gemini' }
            Install-Context 'gemini' (Join-Path $geminiHome 'GEMINI.md') (Join-Path $guidanceRoot 'gemini.md') $replaceExistingGuidance
        }
        { $_ -in @('-h', '--help', 'help') } { Show-Usage; exit 0 }
        default { throw "Unknown agent: $agent" }
    }
}
