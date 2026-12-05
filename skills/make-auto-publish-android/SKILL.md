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
- Prefer two separate manual `workflow_dispatch` workflows when the operator wants to decide later whether a build should be released: one workflow builds, signs, verifies, and stores an AAB with provenance; a second accepts the exact successful build run ID, verifies that artifact, and publishes it without rebuilding. Do not add push, merge, or scheduled publish triggers. If the user requests one workflow instead, expose separate build-only and publish-existing-artifact operations; do not make build implicitly publish.
- Let the operator select the workflow ref and app source ref independently. For an Internal-only app, hard-code the destination to `internal`; do not expose other tracks. Never publish to Production unless the user explicitly requests a Production workflow.
- Allocate version codes uniquely during build without needing Play API credentials. Prevent parallel publish operations from racing. Preserve the exact source SHA and AAB checksum as provenance, and validate the selected artifact's originating workflow run before upload.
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
- Remember that GitHub Actions secrets are write-only: once configured, any machine (macOS, Linux, Windows, or browser) can trigger GitHub Actions to build and sign AABs, but GitHub will never return secret values for local signing. Keep a separate encrypted offline backup of the `.p12` upload keystore for local builds.

## GitHub environment, secrets, and SDK workflow setup

Do not treat a merged workflow YAML as a completed setup. Configure and verify the live GitHub environment before calling the workflow ready:

1. **Create the release environment and actor allowlist:**
   ```sh
   gh api --method PUT repos/OWNER/REPO/environments/android-internal-testing
   gh variable set <APP>_RELEASE_ACTORS --repo OWNER/REPO --body '["<github-username>"]'
   ```
2. **Verify and upload the 4 signing secrets via stdin** (never via `--body` or printed to logs):
   - Read the keystore password from the OS credential store (e.g. macOS Keychain via `security find-generic-password`) into a `umask 077` temporary directory with an `EXIT` cleanup trap.
   - Verify the alias and SHA-256 certificate fingerprint with `keytool -list -v -keystore "$KEYSTORE" -storetype PKCS12 -alias "$ALIAS" -storepass:file "$PW_FILE"` before uploading.
   - Pipe `<APP>_UPLOAD_KEYSTORE_BASE64`, `<APP>_UPLOAD_STORE_PASSWORD`, `<APP>_UPLOAD_KEY_PASSWORD`, and `<APP>_UPLOAD_KEY_ALIAS` into `gh secret set --repo OWNER/REPO --env android-internal-testing`.
   - Confirm only secret names and variable values with `gh secret list --repo OWNER/REPO --env android-internal-testing` and `gh variable list --repo OWNER/REPO`.
3. **Android SDK action pitfall (`android-actions/setup-android@v3`):** Always set `packages: platform-tools` explicitly. The action's default `packages: tools platform-tools` fails on modern Android SDK Manager because Google removed the legacy `tools` package.
4. **Release shrinking check:** Before shipping a release AAB, verify the `release` build type enables `minifyEnabled = true` and `shrinkResources = true` (and preserves `SourceFile,LineNumberTable` in ProGuard rules for readable Play Console crash traces).
5. **Verify both operations live on GitHub Actions:**
   - Dispatch `build_verify` (`source_ref=main`, next unused `release_version_code`) and watch with `gh run watch --exit-status`. Confirm the signed AAB + `provenance.json` artifact is uploaded and passes `jarsigner -verify` and fingerprint verification.
   - When verifying the originating build run via `gh api "repos/$GITHUB_REPOSITORY/actions/runs/$ARTIFACT_RUN_ID"`, check `.id` (not `.run_id`, which is `null` on the runs endpoint).
   - For multiline service-account JSON stored in macOS Keychain via `security -i`, base64-encode before piping via stdin (hex-encoding a ~2.4 KB JSON exceeds `security -i`'s 4096-byte line limit; base64 stays ~3.2 KB and keeps credentials out of process `argv`).
6. **Lock down the release environment (mandatory):** Restrict `android-internal-testing` to branch `main` only (in addition to the job-level `github.actor` + `github.triggering_actor` allowlist) so secrets are never accessible from non-`main` branches or PRs:
   ```sh
   gh api --method PUT repos/OWNER/REPO/environments/android-internal-testing --input - <<'EOF'
   {"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}
   EOF
   gh api --method POST repos/OWNER/REPO/environments/android-internal-testing/deployment-branch-policies \
     -f name="main" -f type="branch"
   ```

## Mandatory vs. optional steps

- **Mandatory (all signed CI setups):**
  - `workflow_dispatch`-only release workflow (no push/PR triggers) with job-level `github.actor` + `github.triggering_actor` check against `<APP>_RELEASE_ACTORS`.
  - Release environment (`android-internal-testing`) locked to branch `main` via deployment branch policy.
  - Dedicated PKCS#12 upload keystore verified with `keytool` (alias + SHA-256 fingerprint) and piped via stdin into the 4 `<APP>_UPLOAD_*` environment secrets; keep an offline encrypted backup separately.
  - `android-actions/setup-android@v3` configured with `packages: platform-tools`.
  - Release build type verified with `minifyEnabled = true`, `shrinkResources = true`, and `SourceFile,LineNumberTable` in ProGuard rules.
  - Live `build_verify` run verified green on GitHub Actions with signed AAB + `provenance.json` artifact.
- **Mandatory when automated Play Internal publishing is requested (optional for build-only / manual Play upload):**
  - Dedicated Google Cloud project with Google Play Android Developer API enabled and app-specific publisher service account (`<app>-play-publisher@<project>.iam.gserviceaccount.com`).
  - Service-account JSON key stored in OS credential store (base64 via `security -i` stdin on macOS) and piped via stdin to `<APP>_PLAY_SERVICE_ACCOUNT_JSON`, with temporary download deleted.
  - App-scoped Play Console invite for that service account (**View app information** + **Release apps to testing tracks** only; Production, Financial, and Account permissions off).
  - Workflow originating-run check using `.id` (not `.run_id`) and live `publish_artifact_internal` verification on GitHub Actions.
- **Optional:**
  - Single-command `build_and_publish_internal` operation (when explicitly requested by the owner): runs unit tests, lint, signed AAB build, `jarsigner` + fingerprint verification, saves the AAB/provenance artifact, and immediately publishes to `tracks: internal` in one manual `workflow_dispatch` run — still gated by the actor allowlist and `main`-only environment branch policy, with no push/PR triggers.
  - Immutable release Git tag created only after a successful Play edit commit.
  - Chrome DevTools MCP (`chrome-devtools-mcp@latest --autoConnect` on Node 20+) when automating Cloud/Play Console UI steps in Chrome.

## Play Console setup

Only add Play publishing when the user requests it. A publishing setup generally needs a Google Cloud project with the Google Play Android Developer API enabled, a publisher service account, and a minimal per-app Play Console grant for viewing app information and releasing to testing tracks. Production, financial, and account-administration permissions are not needed for testing-track releases.

The user must complete steps that require account consent, downloads, or Play Console permissions. Store the downloaded service-account JSON as a repository secret; do not commit it or paste it into chat. API enablement and the app-level Play Console grant are both required.

For a two-step build-then-publish setup, document the exact secret names the workflows require. A project-prefixed name such as `<APP>_PLAY_SERVICE_ACCOUNT_JSON` is clear and reusable; replace `<APP>` with the app's chosen prefix and use that name consistently. Verify that the required secret is configured and that its service account has the app-level Play grant before calling publishing ready. A successful manual upload in Play Console does not verify the GitHub Actions credential or workflow permissions.

Official setup references: [Android Publisher API getting started](https://developers.google.com/android-publisher/getting_started) and [Play Console user permissions](https://support.google.com/googleplay/android-developer/answer/9844686?hl=en).

## Repository and runner setup

1. Inspect the target project’s workflows, Git remotes, application ID, Gradle tasks, Play configuration, runner labels, and `AGENTS.md` rules. Check the live repository settings and runner state; do not infer them from an old README.
2. Keep ordinary PR CI on a GitHub-hosted runner such as `ubuntu-24.04`. Keep signing and publishing in a separate manual release workflow.
3. Make the workflow accept the app source ref independently from the workflow ref. Use only intended runner labels and keep untrusted PR code off self-hosted runners.
4. Test locally where credentials and SDKs are available, then run PR CI. Do not publish to Play as a test unless the user explicitly asks for an end-to-end publish.
5. Open or update the requested PR and monitor its checks. Do not merge unless the user explicitly asks.

## Release provenance and commands

Treat every successfully published testing-track release as a source-code checkpoint. Record the workflow run ID, source ref, exact source SHA, selected operation, and AAB SHA-256 with the artifact. For an already-built AAB, use the source SHA in that artifact’s provenance rather than tagging the workflow’s current checkout.

Prefer creating a release tag in a separate GitHub-hosted job that runs only after a successful Play commit, has narrowly scoped `contents: write` permission, and does not check out or execute the selected app source. Keep tag-writing credentials out of the build process. Do not create release tags for build-only runs.

Use placeholders in examples and commands, and inspect the workflow’s actual input names before dispatching. For example:

```sh
gh workflow run build-android-aab.yml --repo OWNER/REPO --ref main \
  -f source_ref=APP_SOURCE_REF
```

After reviewing the successful build artifact, publish it only when asked by dispatching the publish workflow with the exact build run ID, using the actual input name documented in that repository. Watch the exact run and do not report a release complete until the workflow succeeds through the Play edit commit and the release is visible in the selected testing track. If an upload fails before the edit commit, inspect that run before retrying; it may have left an uncommitted bundle.
