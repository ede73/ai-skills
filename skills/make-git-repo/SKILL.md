---
name: make-git-repo
description: Set up or adjust GitHub repository rules, branch protection, Actions access, and safe Git workflows for a project.
metadata:
  short-description: Configure GitHub repo rules and protection
---

# Git repository setup and maintenance

Use this skill when creating or adjusting a GitHub repository, ruleset, branch protection, Actions access, or remote Git workflow. Inspect the target repository and its live settings before making changes; repository policies vary, so do not infer them from an old README or another project.

## Create repositories privately first

Default to creating a new repository as private while its contents, history, CI, and access settings are being prepared. Publicize it only when the user explicitly requests that change. Before changing visibility, review the complete history and current files for secrets, credentials, private data, and material that should not be public.

## Match existing repository settings when requested

Ask whether the user has one or more existing repositories whose settings they want mirrored on the target repository. If they do, inspect the live rulesets, branch protections, Actions permissions, runner policies, and required checks on those references, then compare them with the target and report differences before applying changes. Preserve only settings the user asks to reuse and adapt repository-specific values. If they have no reference repositories, establish the desired policy from their requirements instead of copying an unrelated project’s configuration.

Use GitHub CLI or API to inspect live state, for example:

```sh
gh auth status
gh api repos/OWNER/REPO/rulesets
gh api repos/OWNER/REPO/actions/permissions
gh api repos/OWNER/REPO/actions/runners
```

Inspect the repository’s default branch, existing workflow files, organization policies, and applicable `AGENTS.md` instructions before editing settings. Report proposed changes and material differences clearly.

## Branch and push workflow

- Before every push, inspect the current branch, worktree, remotes, and destination. Push to an explicitly named task branch by default.
- Push to the default branch only when the user explicitly requests it and the live repository policy permits it. Use a normal fast-forward push; never force-push or rewrite remote history.
- Follow the repository’s actual branch rules and bypass policy. Do not add an admin bypass or broaden an existing bypass unless the user requests that policy.
- If a push is rejected, report the exact rule or check that blocked it. Do not work around repository policy without explicit authorization.
- If a commit reaches the default branch unintentionally, stop and report the exact remote state. Do not attempt an automatic repair by changing remote history.

## GitHub Actions and self-hosted runners

- Keep untrusted pull-request code on GitHub-hosted runners with no signing or publishing secrets.
- Use self-hosted runners only for trusted work that requires them. Inspect the live runner inventory, labels, repository access, and workflow actor checks before assigning jobs.
- Put authorization checks before runner allocation and before secret access. Runner labels route jobs; they do not authorize them.
- Make releases or other privileged operations manual unless the user explicitly requests automation. Do not add push or pull-request triggers to a privileged workflow by default.
- Grant workflows the minimum required permissions. Do not expose secrets to forked or otherwise untrusted pull requests.

## Verify and report

After changing repository configuration, read back the live settings and verify the resulting rules, permissions, checks, and runner access. Review the workflow diff and run relevant validation where available. Report the repository, branch, settings changed, and verification result; do not claim a setting is active until the live API confirms it.
