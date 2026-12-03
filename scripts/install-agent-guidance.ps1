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
'@ | Write-Output
}

if (-not $Agents -or $Agents.Count -eq 0) {
    Show-Usage
    exit 0
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$guidanceRoot = Join-Path $repoRoot 'agent-guidance'
$sharedFile = Join-Path $guidanceRoot 'shared.md'
$marker = '<!-- ai-skills managed global guidance v1 -->'
if (-not (Test-Path -LiteralPath $sharedFile -PathType Leaf)) {
    throw "Shared guidance source not found: $sharedFile"
}

function Install-Context([string] $agent, [string] $outputPath, [string] $localPath, [string] $agentFile) {
    if (-not (Test-Path -LiteralPath $agentFile -PathType Leaf)) {
        throw "Agent guidance source not found: $agentFile"
    }

    $parent = Split-Path -Parent $outputPath
    New-Item -ItemType Directory -Path $parent -Force | Out-Null

    if (Test-Path -LiteralPath $outputPath) {
        $existing = [IO.File]::ReadAllText($outputPath)
        if (-not $existing.Contains($marker)) {
            if (Test-Path -LiteralPath $localPath) {
                throw "Both managed output and local overlay exist; refusing to overwrite: $outputPath"
            }
            [IO.File]::Copy($outputPath, $localPath, $false)
            Write-Output "Preserved existing $agent instructions in $localPath"
        }
    }

    $parts = [System.Collections.Generic.List[string]]::new()
    $parts.Add($marker)
    $parts.Add([IO.File]::ReadAllText($sharedFile))
    $parts.Add('---')
    $parts.Add([IO.File]::ReadAllText($agentFile))
    if (Test-Path -LiteralPath $localPath -PathType Leaf) {
        $parts.Add("---`n# [$($agent.ToUpperInvariant()) LOCAL OVERLAY] Preserved machine-specific instructions`n")
        $parts.Add([IO.File]::ReadAllText($localPath))
    }

    $tempPath = Join-Path $parent ".ai-skills-guidance.$PID.tmp"
    $encoding = [System.Text.UTF8Encoding]::new($false)
    [IO.File]::WriteAllText($tempPath, ($parts -join "`n`n"), $encoding)
    Move-Item -LiteralPath $tempPath -Destination $outputPath -Force
    Write-Output "Installed $agent global instructions: $outputPath"
}

$seen = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($agent in $Agents) {
    if (-not $seen.Add($agent)) { continue }
    switch ($agent.ToLowerInvariant()) {
        'codex' {
            $codexHome = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $HOME '.codex' }
            Install-Context 'codex' (Join-Path $codexHome 'AGENTS.md') (Join-Path $codexHome 'AGENTS.local.md') (Join-Path $guidanceRoot 'codex.md')
        }
        'gemini' {
            $geminiHome = if ($env:GEMINI_HOME) { $env:GEMINI_HOME } else { Join-Path $HOME '.gemini' }
            Install-Context 'gemini' (Join-Path $geminiHome 'GEMINI.md') (Join-Path $geminiHome 'GEMINI.local.md') (Join-Path $guidanceRoot 'gemini.md')
        }
        { $_ -in @('-h', '--help', 'help') } { Show-Usage; exit 0 }
        default { throw "Unknown agent: $agent" }
    }
}
