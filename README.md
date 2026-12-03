# AI Skills

Reusable agent skills live in `skills/`. Shared executable programs used by one or more skills live in `programs/`.

## Install the skills

From the repository root, run `./install.sh` to see help. Select one or more agents:

```sh
./install.sh codex
./install.sh gemini
./install.sh claude
./install.sh antigravity
./install.sh all
```

On Windows PowerShell, use `.\install.ps1 gemini codex` or `.\install.ps1 all` (or `.\install.ps1` to see help). The Bash installer also works from WSL or Git Bash.

The installers link each skill folder separately, so each agent finds `<skill>/SKILL.md` at the expected depth and picks up repository updates. They move conflicting non-Git copies to `~/.agent-skill-install-backups/` before linking the repository version. A destination that is itself a Git checkout is left untouched and reported, while the installer continues with the other skills.

Both Codex and Gemini CLI use `~/.agents/skills/`, so each skill has one live link for both agents. Gemini CLI also recognizes `~/.gemini/skills/` as an alias; the installer removes matching links from that legacy location or backs up conflicting copies to avoid duplicate skill discovery. Claude uses `~/.claude/skills/`, and Antigravity uses `~/.gemini/antigravity/skills/`. `~/.codex` is also used for Codex configuration and can contain older/local skill installs. After installation, verify Gemini with `gemini skills list --all` or `/skills list` inside Gemini CLI.

Selecting `codex` or `gemini` also installs shared global instructions. Edit the root `AGENTS.md` for durable rules shared by both agents and `agent-guidance/codex.md` or `agent-guidance/gemini.md` for tagged, agent-specific behavior. Add stable machine-specific instructions to the root `AGENTS.local.md`; it is ignored by Git and included by the installer on this machine. After pulling changes to this repository, rerun `./install.sh codex gemini` (or `.\install.ps1 codex gemini`) to refresh both agents' instruction files.

The guidance installer renders Codex instructions to `$CODEX_HOME/AGENTS.md` (default `~/.codex/AGENTS.md`) and Gemini CLI instructions to `~/.gemini/GEMINI.md`. It manages a marked region and preserves existing instructions outside that region across updates. The tracked global source stays generic and points to detailed skills when relevant; local overrides and project-specific rules stay out of Git. It does not modify `config.toml`, Gemini `settings.json`, or Antigravity's separate `config/agents/AGENTS.md`.

By default, an unmanaged existing global instruction file is preserved after the managed region. To deliberately replace it after reviewing and migrating its rules, run `./install.sh codex gemini --replace-existing-guidance`. The installer first writes a timestamped `.pre-ai-skills` backup beside each replaced file. Do not use this option until important local and project-specific rules have been moved to `AGENTS.local.md` or the relevant repository's instructions.

## Install the shared resource coordinator

The resource coordinator reserves user-declared physical devices and equipment across Codex and Claude chats. Builds and generic machine capacity are not shared resources and do not use leases. Sustained physical-device sessions use leases; brief ADB commands do not. App installs, file transfers, screenshots, and pairing/status checks run immediately, even when a device has an active session lease. Install its skill links and add/update the routing note in both global agent instruction files with:

```sh
./skills/resource-coordinator/scripts/install-global.sh
```

Its inventory and live reservations are stored outside this repository under `~/.local/share/resource-coordinator/` by default, so availability can be changed without editing a skill. Use the skill's `register` command to add or update resources the user reports.
