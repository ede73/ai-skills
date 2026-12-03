#!/usr/bin/env bash
set -eo pipefail

usage() {
  cat <<'EOF'
Install skills from this ai-skills checkout using per-skill links.

Usage:
  ./install.sh                 Show this help
  ./install.sh codex           Install for Codex (~/.agents/skills)
  ./install.sh gemini          Install for Gemini CLI (~/.agents/skills)
  ./install.sh claude          Install for Claude (~/.claude/skills)
  ./install.sh antigravity     Install for Antigravity (~/.gemini/antigravity/skills)
  ./install.sh gemini codex    Install for multiple agents
  ./install.sh codex --replace-existing-guidance
                              Back up and replace unmanaged global instructions
  ./install.sh all             Install for all supported agents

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
replace_existing_guidance=0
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
    claude) add_platform claude ;;
    antigravity|agy) add_platform antigravity ;;
    all) add_platform codex; add_platform gemini; add_platform claude; add_platform antigravity ;;
    --replace-existing-guidance) replace_existing_guidance=1 ;;
    -h|--help|help) usage; exit 0 ;;
    *) printf 'Unknown agent: %s\n\n' "$arg" >&2; usage >&2; exit 2 ;;
  esac
done
if ((${#platforms[@]} == 0)); then
  usage >&2
  exit 2
fi
if ((replace_existing_guidance == 1)) && [[ ! " ${platforms[*]} " =~ [[:space:]](codex|gemini)[[:space:]] ]]; then
  printf '%s\n' '--replace-existing-guidance requires codex or gemini.' >&2
  exit 2
fi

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
    codex|gemini) printf '%s\n' "$HOME/.agents/skills" ;;
    claude) printf '%s\n' "$HOME/.claude/skills" ;;
    antigravity) printf '%s\n' "$HOME/.gemini/antigravity/skills" ;;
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

  # Gemini also discovers ~/.agents/skills. Remove or archive matching entries
  # from its legacy ~/.gemini/skills root so the same skills are not found twice.
  if [[ "$platform" == gemini ]]; then
    legacy_root="$HOME/.gemini/skills"
    if [[ -d "$legacy_root" ]]; then
      for source in "${skill_sources[@]}"; do
        legacy_dest="$legacy_root/$(skill_name "$source")"
        [[ -e "$legacy_dest" || -L "$legacy_dest" ]] || continue
        if [[ -L "$legacy_dest" ]]; then
          legacy_target="$(resolved_link_target "$legacy_dest" || true)"
          if [[ "$legacy_target" == "$source" ]]; then
            unlink "$legacy_dest"
            printf 'Removed duplicate Gemini link: %s\n' "$legacy_dest"
            continue
          fi
        elif [[ -d "$legacy_dest" && ( -e "$legacy_dest/.git" || -L "$legacy_dest/.git" ) ]]; then
          printf 'Skipped existing Gemini Git checkout (left unchanged): %s\n' "$legacy_dest" >&2
          skipped=$((skipped + 1))
          continue
        fi
        mkdir -p "$backup_root/gemini-legacy"
        mv "$legacy_dest" "$backup_root/gemini-legacy/$(skill_name "$source")"
        printf 'Backed up legacy Gemini path: %s -> %s\n' "$legacy_dest" "$backup_root/gemini-legacy/$(skill_name "$source")"
        backed_up=$((backed_up + 1))
      done
      rmdir "$legacy_root" 2>/dev/null || true
    fi
  fi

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

guidance_agents=()
for platform in "${platforms[@]}"; do
  case "$platform" in
    codex|gemini) guidance_agents+=("$platform") ;;
  esac
done
if ((${#guidance_agents[@]} > 0)); then
  guidance_args=("${guidance_agents[@]}")
  if ((replace_existing_guidance == 1)); then
    guidance_args+=(--replace-existing-guidance)
  fi
  "$script_dir/scripts/install-agent-guidance.sh" "${guidance_args[@]}"
fi

printf 'Installation finished: %s new link(s), %s existing path(s) backed up, %s Git checkout(s) skipped.\n' "$linked" "$backed_up" "$skipped"
if ((backed_up > 0)); then
  printf 'Backups: %s\n' "$backup_root"
fi
