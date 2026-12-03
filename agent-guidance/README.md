# Shared global instructions

The repository-root `AGENTS.md` is the version-controlled shared source for global Codex and Gemini CLI instructions. This directory holds the agent-specific additions.

Keep the sources durable and generic. Do not promote temporary task restrictions, one-time workflow decisions, or individual project exceptions into global guidance. Put temporary restrictions in the task, project rules in the relevant repository, and stable machine or user preferences in `AGENTS.local.md`.

- `codex.md` contains rules tagged `[CODEX ONLY]`.
- `gemini.md` contains rules tagged `[GEMINI CLI ONLY]`.

The installer renders the root `AGENTS.md`, the selected agent's file, and the optional untracked root `AGENTS.local.md` inside a marked region of the agent's global context file. On first install it keeps existing instructions outside the region; later updates replace only the managed region. Root `AGENTS.local.md` is for short, stable user or machine preferences and is ignored by Git. Do not put settings, credentials, private paths, or project-specific personal history in tracked shared sources.

Run `./install.sh codex gemini` after updating or pulling this repository. This refreshes Codex's `AGENTS.md` and Gemini CLI's `GEMINI.md` without editing either agent's settings file. The installer does not install this guidance into Antigravity's separate configuration tree.
