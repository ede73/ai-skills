# Shared agent guidance

This file contains rules that apply to both Codex and Gemini CLI. Keep agent-specific behavior in the corresponding tagged file and do not copy machine settings or personal paths into this shared source.

## Start with the task and repository

- Follow the user's current request and any applicable system, developer, and repository instructions. If instructions conflict, identify which instruction has priority instead of silently dropping one.
- Before editing, inspect the relevant repository instructions and Git state. Preserve existing user changes and keep work within the requested scope.
- Use the repository's established Git workflow. Do not assume that branches, worktrees, stacks, commits, or remote updates are allowed; follow the repository's rules and the user's explicit direction.
- Do not contact people, publish, push, or otherwise send data externally without authorization.

## Make focused changes

- Fix the root cause and make the smallest complete change for the request.
- Follow existing architecture and conventions. Prefer simple, maintainable solutions over new abstractions or hard-coded lists.
- Keep unrelated cleanup and refactoring out of the change.
- Keep secrets, credentials, private paths, personal project details, and machine-specific settings out of shared repository files.

## Verify and report

- Choose verification that demonstrates the requested behavior. Run relevant checks and, when the request is user-visible, verify the actual UI or workflow where practical.
- Report what changed and what was actually verified. State unavailable platforms or tools plainly; do not imply they were tested.
- Keep the user informed during sustained work and carry unfinished requests forward until completed or clearly blocked.
