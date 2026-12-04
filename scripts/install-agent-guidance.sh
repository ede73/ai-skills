#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Render shared global instructions for Codex and Gemini CLI.

Usage:
  ./scripts/install-agent-guidance.sh codex
  ./scripts/install-agent-guidance.sh gemini
  ./scripts/install-agent-guidance.sh codex gemini
  ./scripts/install-agent-guidance.sh codex --replace-existing-guidance
EOF
}

if (($# == 0)); then
  usage
  exit 0
fi

agents=()
replace_existing_guidance=0
for argument in "$@"; do
  normalized_argument="$(printf '%s' "$argument" | tr '[:upper:]' '[:lower:]')"
  case "$normalized_argument" in
    codex|gemini) agents+=("$normalized_argument") ;;
    --replace-existing-guidance) replace_existing_guidance=1 ;;
    -h|--help|help) usage; exit 0 ;;
    *) printf 'Unknown argument: %s\n\n' "$argument" >&2; usage >&2; exit 2 ;;
  esac
done
if ((${#agents[@]} == 0)); then
  usage >&2
  exit 2
fi

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
repo_root="$(cd "$script_dir/.." && pwd -P)"
guidance_root="$repo_root/agent-guidance"
shared_file="$repo_root/AGENTS.md"
local_file="$repo_root/AGENTS.local.md"

if [[ ! -f "$shared_file" ]]; then
  printf 'Shared guidance source not found: %s\n' "$shared_file" >&2
  exit 1
fi

install_context() {
  local agent="$1"
  local output_path="$2"
  local agent_file="$3"
  local replace_existing_guidance="$4"
  local start_marker='<!-- ai-skills:start -->'
  local end_marker='<!-- ai-skills:end -->'
  local temp_block temp_output start_count end_count

  if [[ ! -f "$agent_file" ]]; then
    printf 'Agent guidance source not found: %s\n' "$agent_file" >&2
    return 1
  fi

  mkdir -p "$(dirname "$output_path")"
  temp_block="$(mktemp "$(dirname "$output_path")/.ai-skills-block.XXXXXX")"
  temp_output="$(mktemp "$(dirname "$output_path")/.ai-skills-guidance.XXXXXX")"
  {
    printf '%s\n\n' "$start_marker"
    cat "$shared_file"
    printf '\n---\n\n'
    cat "$agent_file"
    printf '\n## Detailed guidance references\n\n'
    printf '%s\n' "- Android emulator testing: \`$repo_root/skills/android-testing/SKILL.md\`" \
      "- Kotlin Multiplatform testing: \`$repo_root/skills/kotlin-multiplatform-testing/SKILL.md\`" \
      "- iOS simulator testing: \`$repo_root/skills/ios-testing/SKILL.md\`" \
      "- Personal data safety: \`$repo_root/skills/personal-data-safety/SKILL.md\`" \
      "- Shared device coordination: \`$repo_root/skills/resource-coordinator/SKILL.md\`"
    if [[ -f "$local_file" ]]; then
      printf '\n---\n\n# [LOCAL OVERRIDE] Machine-specific guidance (not tracked by Git)\n\n'
      cat "$local_file"
    fi
    printf '\n%s\n' "$end_marker"
  } > "$temp_block"

  if [[ -f "$output_path" ]]; then
    if ((replace_existing_guidance == 1)); then
      local backup_path="${output_path}.pre-ai-skills.$(date '+%Y%m%d-%H%M%S')-$$"
      cp -p "$output_path" "$backup_path"
      cp "$temp_block" "$temp_output"
      printf 'Backed up existing global instructions: %s\n' "$backup_path"
    else
      start_count="$(grep -Fxc "$start_marker" "$output_path" || true)"
      end_count="$(grep -Fxc "$end_marker" "$output_path" || true)"
      if [[ "$start_count" == 0 && "$end_count" == 0 ]]; then
        cat "$temp_block" "$output_path" > "$temp_output"
      elif [[ "$start_count" == 1 && "$end_count" == 1 ]]; then
        awk -v start="$start_marker" -v end="$end_marker" '
          FNR == NR { block[++count] = $0; next }
          $0 == start { for (i = 1; i <= count; i++) print block[i]; in_block = 1; next }
          in_block && $0 == end { in_block = 0; next }
          !in_block { print }
        ' "$temp_block" "$output_path" > "$temp_output"
      else
        rm -f "$temp_block" "$temp_output"
        printf 'Incomplete or duplicate guidance markers; refusing to overwrite: %s\n' "$output_path" >&2
        return 1
      fi
    fi
  else
    cp "$temp_block" "$temp_output"
  fi
  mv -f "$temp_output" "$output_path"
  rm -f "$temp_block"
  printf 'Installed %s global instructions: %s\n' "$agent" "$output_path"
}

seen_codex=0
seen_gemini=0
for agent in "${agents[@]}"; do
  case "$agent" in
    codex)
      if ((seen_codex == 0)); then
        codex_home="${CODEX_HOME:-$HOME/.codex}"
        install_context codex "$codex_home/AGENTS.md" "$guidance_root/codex.md" "$replace_existing_guidance"
        seen_codex=1
      fi
      ;;
    gemini)
      if ((seen_gemini == 0)); then
        gemini_home="${GEMINI_HOME:-$HOME/.gemini}"
        install_context gemini "$gemini_home/GEMINI.md" "$guidance_root/gemini.md" "$replace_existing_guidance"
        seen_gemini=1
      fi
      ;;
  esac
done
