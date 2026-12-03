#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Render shared global instructions for Codex and Gemini CLI.

Usage:
  ./scripts/install-agent-guidance.sh codex
  ./scripts/install-agent-guidance.sh gemini
  ./scripts/install-agent-guidance.sh codex gemini
EOF
}

if (($# == 0)); then
  usage
  exit 0
fi

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
guidance_root="$(cd "$script_dir/../agent-guidance" && pwd -P)"
shared_file="$guidance_root/shared.md"

if [[ ! -f "$shared_file" ]]; then
  printf 'Shared guidance source not found: %s\n' "$shared_file" >&2
  exit 1
fi

install_context() {
  local agent="$1"
  local output_path="$2"
  local local_path="$3"
  local agent_file="$4"
  local marker='<!-- ai-skills managed global guidance v1 -->'
  local temp_path

  if [[ ! -f "$agent_file" ]]; then
    printf 'Agent guidance source not found: %s\n' "$agent_file" >&2
    return 1
  fi

  mkdir -p "$(dirname "$output_path")"

  if [[ -e "$output_path" && ! -L "$output_path" ]] && ! grep -Fq "$marker" "$output_path"; then
    if [[ -e "$local_path" ]]; then
      printf 'Both managed output and local overlay exist; refusing to overwrite: %s\n' "$output_path" >&2
      return 1
    fi
    cp -p "$output_path" "$local_path"
    printf 'Preserved existing %s instructions in %s\n' "$agent" "$local_path"
  elif [[ -L "$output_path" ]] && ! grep -Fq "$marker" "$output_path" 2>/dev/null; then
    if [[ -e "$local_path" ]]; then
      printf 'Both managed output and local overlay exist; refusing to overwrite: %s\n' "$output_path" >&2
      return 1
    fi
    cat "$output_path" > "$local_path"
    printf 'Preserved existing %s instructions in %s\n' "$agent" "$local_path"
  fi

  temp_path="$(mktemp "$(dirname "$output_path")/.ai-skills-guidance.XXXXXX")"
  {
    printf '%s\n\n' "$marker"
    cat "$shared_file"
    printf '\n---\n\n'
    cat "$agent_file"
    if [[ -f "$local_path" ]]; then
      printf '\n---\n\n# [%s LOCAL OVERLAY] Preserved machine-specific instructions\n\n' "$agent"
      cat "$local_path"
    fi
  } > "$temp_path"
  mv -f "$temp_path" "$output_path"
  printf 'Installed %s global instructions: %s\n' "$agent" "$output_path"
}

seen_codex=0
seen_gemini=0
for agent in "$@"; do
  normalized="$(printf '%s' "$agent" | tr '[:upper:]' '[:lower:]')"
  case "$normalized" in
    codex)
      if ((seen_codex == 0)); then
        codex_home="${CODEX_HOME:-$HOME/.codex}"
        install_context codex "$codex_home/AGENTS.md" "$codex_home/AGENTS.local.md" "$guidance_root/codex.md"
        seen_codex=1
      fi
      ;;
    gemini)
      if ((seen_gemini == 0)); then
        gemini_home="${GEMINI_HOME:-$HOME/.gemini}"
        install_context gemini "$gemini_home/GEMINI.md" "$gemini_home/GEMINI.local.md" "$guidance_root/gemini.md"
        seen_gemini=1
      fi
      ;;
    -h|--help|help) usage; exit 0 ;;
    *) printf 'Unknown agent: %s\n\n' "$agent" >&2; usage >&2; exit 2 ;;
  esac
done
