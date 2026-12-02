#!/usr/bin/env bash
set -euo pipefail

skill_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
codex_skills="${HOME}/.agents/skills"
claude_skills="${HOME}/.claude/skills"
mkdir -p "$codex_skills" "$claude_skills" "${HOME}/.codex" "${HOME}/.claude"

ensure_link() {
  local path="$1"
  local target="$2"
  if [[ -L "$path" ]]; then
    local current
    current="$(cd "$(dirname "$path")" && readlink "$path")"
    if [[ "$current" == "$target" ]]; then
      return
    fi
    printf 'Refusing to replace existing link: %s -> %s\n' "$path" "$current" >&2
    exit 1
  fi
  if [[ -e "$path" ]]; then
    printf 'Refusing to replace existing path: %s\n' "$path" >&2
    exit 1
  fi
  ln -s "$target" "$path"
}

ensure_link "$codex_skills/resource-coordinator" "$skill_dir"
ensure_link "$claude_skills/resource-coordinator" "$skill_dir"

sync_instruction() {
  local file="$1"
  local instruction_text
  instruction_text="$(cat <<'EOF'
<!-- resource-coordinator:start -->
## Shared physical resource coordination

Use `$resource-coordinator` only before sustained work that occupies a user-declared shared physical device or equipment. Never register or reserve Gradle builds, build scripts, generic CPU/RAM, or general machine capacity; builds proceed without resource leases unless the user explicitly identifies a particular build capacity and asks to coordinate it. Release physical-resource reservations as soon as active use stops; never renew while waiting for approval or between tasks. Quick one-shot ADB operations—including pairing/status checks, app installs, file pushes/pulls, and screenshots—must run immediately without checking or waiting on device leases.
<!-- resource-coordinator:end -->
EOF
  )"
  python3 - "$file" "$instruction_text" <<'PY'
from pathlib import Path
import re
import sys

path = Path(sys.argv[1])
replacement = sys.argv[2]
start = "<!-- resource-coordinator:start -->"
end = "<!-- resource-coordinator:end -->"
existing = path.read_text(encoding="utf-8") if path.exists() else ""
pattern = re.compile(re.escape(start) + r".*?" + re.escape(end), re.DOTALL)
updated, count = pattern.subn(replacement, existing)
if count == 0:
    updated = existing.rstrip() + "\n\n" + replacement + "\n"
else:
    updated = updated.rstrip() + "\n"
path.write_text(updated, encoding="utf-8")
PY
}

sync_instruction "${HOME}/.codex/AGENTS.md"
sync_instruction "${HOME}/.claude/CLAUDE.md"
printf 'Installed Resource Coordinator links and global instructions for Codex and Claude.\n'
