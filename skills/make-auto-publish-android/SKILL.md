---
name: make-auto-publish-android
description: Set up an owner-controlled manual Android signing, build, and Google Play Internal testing release workflow for an existing Android project.
metadata:
  short-description: Set up manual Android Play release CI
---

# Make an Android app build and publish automatically

Use this skill when asked to add an Android release workflow to an existing Android project. Inspect the target repository first and adapt its Gradle setup, application ID, signing configuration, Play Console app, runners, and repository rules. Keep the repository public or private as the owner requests. Do not create a shadow repository.

## Workflow shape

- Pull requests, including drafts, run unsigned builds and tests on GitHub-hosted runners. They receive no signing or Play secrets and do not run on self-hosted hardware.
- A separate `workflow_dispatch` release workflow runs only after an authorization check and has no push, merge, or pull-request trigger. Check both `github.actor` and `github.triggering_actor` against a repository-configured allowlist or use an equivalent explicit approval gate. Put the check at job level so unauthorized runs do not allocate a self-hosted runner. Do not hard-code a person’s username in reusable instructions.
- Let the operator select the workflow ref and app source ref independently. Support build-and-verify, build-and-publish to an explicitly selected testing track, and publishing an exact earlier AAB artifact without rebuilding it. Never publish to Production unless the user explicitly requests a Production workflow.
- Resolve the next Play version code through the chosen Gradle Play Publisher setup when that is the project’s intended versioning method. Prevent parallel releases from racing for the same version code. Preserve the exact source SHA and AAB checksum as provenance.
- After a successful Play edit commit, optionally create an immutable Git tag that identifies the track and version code and points to the exact source SHA used for the AAB. Do not tag build-only runs, failed publishes, or uncommitted uploads. If a tag already exists, verify its target and never move it.

## Build-only setup

When the user asks only for a signed AAB they can upload manually, set up signing and verification without adding Google Cloud or Play publishing:

- Add a Gradle task that prompts for local keystore and private-key passwords without putting them in process arguments, validates the key alias, and stores the values in the operating system’s protected credential store. On macOS, the `security` CLI and login Keychain are available options. Read credentials only when a signed task needs them.
- Add a task that builds and verifies the signed AAB and reports its exact path. Do not make a build-only task query Play or publish anything.
- Preserve the target project’s existing version-code and version-name behavior. Do not replace Git-derived or otherwise automated versioning with a hard-coded value or a Play lookup unless requested.
- If a GitHub-hosted build is requested, use a separate manual workflow with a selected source ref, an authorization check before runner allocation, read-only repository permissions, and no push/PR triggers. Verify the signer, upload the AAB/checksum/provenance artifact, and remove temporary key material.

## Signing and credential handling

- Keep the original upload keystore unchanged. Determine its actual format with `keytool`; never infer the format from its filename extension.
- Support JKS and PKCS12 according to the format actually in use. Pass an explicit `-storetype`. PKCS12 commonly uses the store password for private-key access and does not support independently changing the key password with `-keypasswd`; verify this against the installed `keytool` and keystore.
- If a CI workflow needs an encrypted keystore copy, create it in a private temporary directory, use generated CI passwords, and verify the alias, certificate fingerprint, and private-key access before creating repository secrets. Never convert a supported PKCS12 keystore to JKS solely to fit a JKS-only helper.
- Use a project-specific secret prefix. Keep secret values, service-account JSON, keystore files, and passwords out of source control, PR builds, logs, and chat. Verify only the names of configured secrets; their values cannot be read back through GitHub.
- Keep local credential storage and GitHub Actions secret injection as separate paths. Do not assume a Keychain lookup is configuration-cache-safe; verify it with the target Gradle version and configuration-cache settings.

## Play Console setup

Only add Play publishing when the user requests it. A publishing setup generally needs a Google Cloud project with the Google Play Android Developer API enabled, a publisher service account, and a minimal per-app Play Console grant for viewing app information and releasing to testing tracks. Production, financial, and account-administration permissions are not needed for testing-track releases.

The user must complete steps that require account consent, downloads, or Play Console permissions. Store the downloaded service-account JSON as a repository secret; do not commit it or paste it into chat. API enablement and the app-level Play Console grant are both required.

Official setup references: [Android Publisher API getting started](https://developers.google.com/android-publisher/getting_started) and [Play Console user permissions](https://support.google.com/googleplay/android-developer/answer/9844686?hl=en).

## Repository and runner setup

1. Inspect the target project’s workflows, Git remotes, application ID, Gradle tasks, Play configuration, runner labels, and `AGENTS.md` rules. Check the live repository settings and runner state; do not infer them from an old README.
2. Keep ordinary PR CI on a GitHub-hosted runner such as `ubuntu-24.04`. Keep signing and publishing in a separate manual release workflow.
3. Make the workflow accept the app source ref independently from the workflow ref. Use only intended runner labels and keep untrusted PR code off self-hosted runners.
4. Test locally where credentials and SDKs are available, then run PR CI. Do not publish to Play as a test unless the user explicitly asks for an end-to-end publish.
5. Open or update the requested PR and monitor its checks. Do not merge unless the user explicitly asks.

## Release provenance and commands

Treat every successfully published testing-track release as a source-code checkpoint. Record the workflow run ID, source ref, exact source SHA, selected operation, and AAB SHA-256 with the artifact. For an already-built AAB, use the source SHA in that artifact’s provenance rather than tagging the workflow’s current checkout.

Prefer creating a release tag in a separate GitHub-hosted job that runs only after a successful Play commit, has narrowly scoped `contents: write` permission, and does not check out or execute the selected app source. Keep tag-writing credentials out of the self-hosted build process.

Use placeholders in examples and commands, and inspect the workflow’s actual input names before dispatching. For example:

```sh
gh workflow run android-release.yml --repo OWNER/REPO --ref WORKFLOW_REF \
  -f operation=build_and_publish_internal -f source_ref=APP_SOURCE_REF
```

For build-only, choose the workflow’s build operation. To publish an earlier artifact without rebuilding, pass its exact workflow run ID using the workflow’s documented input. Watch the exact run and do not report a release complete until the workflow succeeds through the Play edit commit and the release is visible in Play Console. If an upload fails before the edit commit, inspect that run before retrying; it may have left an uncommitted bundle.
