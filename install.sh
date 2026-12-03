#!/usr/bin/env bash
set -eo pipefail

usage() {
  cat <<'EOF'
Install skills from this ai-skills checkout using per-skill links.

Usage:
  ./install.sh                 Show this help
  ./install.sh codex           Install for Codex
  ./install.sh gemini          Install for Gemini CLI
  ./install.sh gemini codex    Install for both
  ./install.sh all             Install for both

The Bash installer works on macOS/Linux, WSL, and Git Bash. Native Windows
PowerShell users can run: ./install.ps1 gemini codex
EOF
}

if (($# == 0)); then
  usage
  exit 0
fi

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
skills_root="$script_dir/skills"
if [[ ! -d "$skills_root" ]]; then
  printf 'Skills directory not found: %s\n' "$skills_root" >&2
  exit 1
fi

platforms=()
add_platform() {
  for existing in "${platforms[@]}"; do
    [[ "$existing" == "$1" ]] && return
  done
  platforms+=("$1")
}

for arg in "$@"; do
  normalized_arg="$(printf '%s' "$arg" | tr '[:upper:]' '[:lower:]')"
  case "$normalized_arg" in
    codex) add_platform codex ;;
    gemini) add_platform gemini ;;
    all) add_platform codex; add_platform gemini ;;
    -h|--help|help) usage; exit 0 ;;
    *) printf 'Unknown agent: %s\n\n' "$arg" >&2; usage >&2; exit 2 ;;
  esac
done

skill_sources=()
for skill_dir in "$skills_root"/*; do
  [[ -d "$skill_dir" && -f "$skill_dir/SKILL.md" ]] || continue
  skill_sources+=("$skill_dir")
done
if ((${#skill_sources[@]} == 0)); then
  printf 'No skill folders containing SKILL.md found in %s\n' "$skills_root" >&2
  exit 1
fi

skill_name() { printf '%s\n' "${1##*/}"; }
platform_root() {
  case "$1" in
    codex) printf '%s\n' "$HOME/.agents/skills" ;;
    gemini) printf '%s\n' "$HOME/.gemini/skills" ;;
  esac
}
resolved_link_target() {
  (cd "$1" 2>/dev/null && pwd -P) || return 1
}

skipped=0
linked=0
backed_up=0
backup_root="$HOME/.agent-skill-install-backups/$(date '+%Y%m%d-%H%M%S')-$$"

for platform in "${platforms[@]}"; do
  root="$(platform_root "$platform")"
  mkdir -p "$root"

  # Migrate the old Codex collection link created by earlier versions of this
  # installer, but only when it points to this checkout's skills directory.
  if [[ "$platform" == codex && -L "$root/ai-skills" ]]; then
    legacy_target="$(resolved_link_target "$root/ai-skills" || true)"
    if [[ "$legacy_target" == "$skills_root" ]]; then
      rm "$root/ai-skills"
      printf 'Removed old collection link: %s\n' "$root/ai-skills"
    fi
  fi

  for source in "${skill_sources[@]}"; do
    dest="$root/$(skill_name "$source")"
    if [[ -L "$dest" ]]; then
      current="$(resolved_link_target "$dest" || true)"
      if [[ "$current" == "$source" ]]; then
        printf 'Already linked: %s -> %s\n' "$dest" "$source"
      else
        mkdir -p "$backup_root/$platform"
        mv "$dest" "$backup_root/$platform/$(skill_name "$source")"
        printf 'Backed up existing link: %s -> %s\n' "$dest" "$backup_root/$platform/$(skill_name "$source")"
        ln -s "$source" "$dest"
        printf 'Linked: %s -> %s\n' "$dest" "$source"
        backed_up=$((backed_up + 1))
        linked=$((linked + 1))
      fi
    elif [[ -e "$dest" ]]; then
      if [[ -d "$dest" && ( -e "$dest/.git" || -L "$dest/.git" ) ]]; then
        printf 'Skipped existing Git checkout (left unchanged): %s\n' "$dest" >&2
        skipped=$((skipped + 1))
      else
        mkdir -p "$backup_root/$platform"
        mv "$dest" "$backup_root/$platform/$(skill_name "$source")"
        printf 'Backed up existing path: %s -> %s\n' "$dest" "$backup_root/$platform/$(skill_name "$source")"
        ln -s "$source" "$dest"
        printf 'Linked: %s -> %s\n' "$dest" "$source"
        backed_up=$((backed_up + 1))
        linked=$((linked + 1))
      fi
    else
      ln -s "$source" "$dest"
      printf 'Linked: %s -> %s\n' "$dest" "$source"
      linked=$((linked + 1))
    fi
  done
done

printf 'Installation finished: %s new link(s), %s existing path(s) backed up, %s Git checkout(s) skipped.\n' "$linked" "$backed_up" "$skipped"
if ((backed_up > 0)); then
  printf 'Backups: %s\n' "$backup_root"
fi
