# Shared global guidance

These rules apply across agents. Keep this file short, durable, and broadly useful. Put agent-specific behavior in the tagged companion files. Keep temporary task restrictions in the task instructions, project-specific rules in that repository's instructions, and stable machine or user preferences in the local override.

## Work carefully

- At the start of a new project chat, inspect applicable instruction files in the workspace, its ancestors, and relevant subdirectories, including ignored `AGENTS.local.md` files. Briefly tell the user when repository-local guidance is present, identify its path, and note that a local override may be temporary. Do this once per chat, not on every turn.
- Follow the user's current request and applicable repository instructions. Resolve conflicts according to instruction priority.
- Before editing, inspect relevant instructions and the repository's current state. Preserve unrelated user changes and stay within the requested scope.
- Fix the root cause with the smallest complete change. Follow the existing architecture and conventions; avoid unrelated cleanup.
- For every user-visible UI change, capture and inspect a screenshot from the current task build. If that cannot be done, record the concrete blocker. Verify the requested behavior with the most relevant practical check, and report what was actually verified.
- When the user authorizes testing an existing synthetic app/account, use the provided test credentials and finish the requested acceptance plan.
- Clean up temporary files and resources created by the task when they are no longer needed.
- Use intent-based names, avoid duplicated or orphaned state, and comment code whose purpose is not clear from its implementation.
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
- When told to work through the TODO or multiple items, **actually execute them** one by one until every unblocked item is `done` or `review` — never end a turn merely acknowledging the queue, asking for unnecessary check-ins, or stopping the whole batch because one item is blocked (mark that item `blocked` with the concrete reason and immediately move to the next queued item).
- Before ending any work turn, audit your work against every item in the prompt and active ledger: mark an item `done` only after implementing and verifying it, and explicitly report what is `done`, `review`, `blocked` (with the exact blocker and next step), or still `queued`. Never silently drop a requested item.

## Load focused guidance when relevant

Read the relevant installed skill before Android or iOS emulator testing. In particular:

- Personal data handling: read `personal-data-safety` whenever a project stores or processes real personal data, including for work that appears unrelated to data handling.

- Android behavior and emulator testing: `android-testing` (`skills/android-testing/SKILL.md` in this repository).
- Kotlin Multiplatform UI testing: `kotlin-multiplatform-testing` (`skills/kotlin-multiplatform-testing/SKILL.md` in this repository).
- iOS simulator testing: `ios-testing` (`skills/ios-testing/SKILL.md` in this repository).
- Sustained work with a user-declared shared device or equipment: `resource-coordinator` (`skills/resource-coordinator/SKILL.md` in this repository).

Do not copy those detailed procedures into global guidance. The installer adds the repository's absolute reference paths to the generated global file so the agent can open the relevant source when needed.
