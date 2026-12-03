# [GEMINI CLI ONLY] Gemini context and commands

- Gemini CLI loads global user context from `~/.gemini/GEMINI.md` by default and workspace context from `GEMINI.md` files. This repository's installer renders the global file from shared and Gemini-specific repository sources.
- Keep machine-specific additions in `GEMINI.local.md`. The guidance installer includes that local overlay after the repository-managed sources and preserves it across updates.
- Use `/memory show` to inspect loaded context and `/memory reload` after changing context files in a running session.
- Gemini CLI supports `@file.md` imports and configurable context filenames, but this setup does not need to change `settings.json`.
- `~/.gemini/config/agents/AGENTS.md` and Antigravity settings belong to a separate Gemini/Antigravity configuration layer; this installer leaves them alone.
