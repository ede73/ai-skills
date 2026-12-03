# Shared global instructions

This directory is the version-controlled source for global Codex and Gemini CLI instructions.

- `shared.md` contains rules for both agents.
- `codex.md` contains rules tagged `[CODEX ONLY]`.
- `gemini.md` contains rules tagged `[GEMINI CLI ONLY]`.

The installer renders the shared file and the selected agent's file into the agent's global context file. It preserves an existing global context file in a neighboring `.local.md` overlay the first time it runs, then includes that overlay in later renders. Edit this directory for shared changes and the local overlay for private, machine-specific guidance. Do not put settings, credentials, private paths, or project-specific personal history in these shared sources.

Run `./install.sh codex gemini` after updating or pulling this repository. This refreshes Codex's `AGENTS.md` and Gemini CLI's `GEMINI.md` without editing either agent's settings file. The installer does not install this guidance into Antigravity's separate configuration tree.
