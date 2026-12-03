# [CODEX ONLY] Codex behavior and file locations

- Codex reads global user instructions from `$CODEX_HOME/AGENTS.md` (`~/.codex/AGENTS.md` when `CODEX_HOME` is unset) and repository instructions from applicable `AGENTS.md` files. Repository instructions closer to the working directory can add or refine guidance.
- Codex and the ChatGPT desktop Codex experience use the shared skill folders under `~/.agents/skills/`. Keep skills linked there by the repository installer.
- If the repository uses `gh-stack`, use its commands to manage stacked branches; do not manipulate a stack with ordinary branch-changing Git commands.
- Keep machine-specific additions in `AGENTS.local.md`. The guidance installer includes that local overlay after the repository-managed sources and preserves it across updates.
