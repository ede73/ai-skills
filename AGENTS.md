# Shared global guidance

These rules apply across agents. Keep this file short, durable, and broadly useful. Put agent-specific behavior in the tagged companion files. Keep temporary task restrictions in the task instructions, project-specific rules in that repository's instructions, and stable machine or user preferences in the local override.

## Work carefully

- Follow the user's current request and applicable repository instructions. Resolve conflicts according to instruction priority.
- Before editing, inspect relevant instructions and the repository's current state. Preserve unrelated user changes and stay within the requested scope.
- Fix the root cause with the smallest complete change. Follow the existing architecture and conventions; avoid unrelated cleanup.
- Verify the requested behavior with the most relevant practical check, and report what was actually verified.
- Do not contact people, publish, push, or send data externally without authorization.
- Keep secrets, credentials, private paths, and personal details out of version-controlled shared guidance.

## Git workflow & worktrees

- Always work with Git: for new or local-only/unpublished private projects, initialize local Git immediately and commit often in the primary checkout (one intent/feature/fix per commit) without unnecessary branches, `gh stack`, or PR ceremony.
- For active projects with a remote `main`, stay in the primary checkout on one focused feature branch per PR (never push directly to remote `main`), and delete the branch after merge.
- Single chat per project = work in the primary checkout with clean commits. Worktrees and `gh stack` are strictly opt-in for parallel chats editing the same mature repository simultaneously (or when explicitly requested by the user or repo instructions), and must be removed immediately after merge.
- Keep temporary task restrictions in the task instructions and project-specific rules in that project's `AGENTS.md`. Use this repository's untracked root `AGENTS.local.md` only for stable user or machine preferences that should apply globally on this machine.

## Prompt extraction & persistent TODO ledger

- Keep one shared cross-session ledger per project at `~/.local/share/agent-todo/<project-key>/todo.md` (sanitized: no secrets or private paths). At the start of project work, read it and reconcile it against current branches, commits, PRs, and tests.
- On every multi-item work prompt (`a, b, c, d`), extract every distinct actionable item into the ledger **before** starting work (`queued` | `in progress` | `blocked` | `review` | `done`). Never rely on chat history alone, and carry earlier unfinished items forward when priorities shift.
- When told to work through the TODO or multiple items, **actually execute them** one by one until the queue is empty or concretely blocked — never end a turn merely acknowledging or summarizing the TODO list without executing.
- Before ending any work turn, audit your work against every item in the prompt and active ledger: mark an item `done` only after implementing and verifying it, and explicitly report what is `done`, `review`, `blocked` (with the exact blocker and next step), or still `queued`. Never silently drop a requested item.

## Load focused guidance when relevant

Read the relevant installed skill before Android or iOS emulator testing. In particular:

- Android behavior and emulator testing: `android-testing` (`skills/android-testing/SKILL.md` in this repository).
- Kotlin Multiplatform UI testing: `kotlin-multiplatform-testing` (`skills/kotlin-multiplatform-testing/SKILL.md` in this repository).
- iOS simulator testing: `ios-testing` (`skills/ios-testing/SKILL.md` in this repository).

Do not copy those detailed procedures into global guidance. The installer adds the repository's absolute reference paths to the generated global file so the agent can open the relevant source when needed.
