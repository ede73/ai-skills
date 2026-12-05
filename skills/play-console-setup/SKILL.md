---
name: play-console-setup
description: Set up or resume Google Play Console developer and app onboarding, publisher API access, and testing-track prerequisites. Use with make-auto-publish-android when a repository needs Play releases.
metadata:
  short-description: Prepare Google Play Console onboarding
---

# Google Play Console setup

Use this skill to prepare a Play Console app and least-privilege publishing access. Pair it with `make-auto-publish-android` for repository workflows. When the user specifies Internal testing only, keep every release path and permission restricted to Internal testing; do not add Production, closed testing, or open testing.

## Pre-flight tool & state check

Before asking the owner to click through consoles or claiming setup is done, check live tool availability and live repository state in one pass:

1. Check `gh auth status`, `gh api repos/OWNER/REPO/environments`, `gh secret list --env <ENV>`, and `gh variable list` — never assume an earlier session created the environment or secrets.
2. Check whether `gcloud` is installed/authenticated and whether browser automation (e.g. Chrome DevTools MCP) is connected.
3. If neither `gcloud` nor browser control is available for Google Cloud Console / Play Console steps, do not stall across multiple turns: give the owner **one consolidated checklist** of the exact console actions needed (create/download the service-account JSON key to `~/Downloads` without pasting it in chat, and invite the service account in Play Console with the exact app-scoped permissions), then finish Keychain + GitHub secret upload + workflow verification immediately once they reply.

## Resume an existing account

- Open the developer account the user supplies and inspect its app list before creating anything. Distinguish the developer account, the Google Cloud project, and the Play Console app record; an account may exist even when this app has no record.
- Reuse the current developer account. Do not create a second account, accept developer agreements, submit legal/export attestations, make a payment, or claim account ownership for the user.
- For a new app record, derive the application ID from the project manifest/build configuration and prepare the app name and other ordinary fields only when the user has authorized creating that app. Verify the exact active Create app form after navigation: read the visible app name and package values and confirm package availability before claiming it is populated. Do not rely on a previously opened tab, a stale accessibility tree, or a remembered form state.
- Choose App rather than Game for a utility/tool. Review the pricing choice and note that switching a free app to paid is unavailable after publishing. Check whether Play's default automatic protection adds installer checks that affect sideloaded builds; explain the effect and leave the decision to the owner if it has not been explicitly authorized.
- The account owner must personally review the Developer Program Policies and U.S. export-law declarations and perform any final Create action that requires accepting them. Do not check the declarations for them. After they complete creation, verify the app appears on the dashboard with the expected name and package before saying the Play Console app exists.
- Preserve a concise resume note in the project TODO or release setup documentation: what account/app setup is complete, the exact owner action remaining, and what to do after it. Do not record developer IDs, credentials, or private account details.

## Publisher API access

- API-based publishing requires a Google Cloud project with the Google Play Android Developer API enabled. Inspect existing projects first; reuse one only if it is dedicated to this app (e.g., `<app-slug>-play-<year>`). If an existing project belongs to another app, create a separate project instead of sharing it.
- Use a separate service account and key for each app's release automation (e.g., `<app-slug>-play-publisher@<project-id>.iam.gserviceaccount.com`). Do not reuse another app's service-account JSON without verifying its existing Play permissions and the user's intent.
- Keep the service-account JSON private: never paste it into chat, commit it, or leave it in a persistent plaintext file. Store it in the OS credential store (e.g. macOS Keychain under `<package-name>.play-publisher`) and pipe it directly via stdin to the GitHub Actions environment secret `<APP>_PLAY_SERVICE_ACCOUNT_JSON`, then delete the temporary downloaded JSON file.
- Grant only the app-level permissions needed for the requested task. Verify the exact permission labels in the live Play Console UI before granting access:
  - In Play Console's **Users and permissions** UI, the release role is commonly **Release apps to testing tracks** (alongside **View app information and download bulk reports (read-only)**). Note that **Release apps to testing tracks** covers testing tracks generally (internal, closed, open), not Internal alone — hard-coding the workflow destination to `internal` constrains the workflow, not the credential itself.
  - Leave **Production**, **Financial**, and **Account-wide** permissions off for testing-track automation. If the owner requested Internal-only access, note the broader testing-track permission scope before granting it, and record that distinction in the repository's release doc.
- Store the service-account JSON and upload keystore as protected CI environment secrets (e.g. environment `android-internal-testing`). Keep signing and publisher credentials out of pull-request jobs and logs. Check secret names only; secret values are not readable after setup.
- Google Play onboarding includes owner-only steps such as agreements, identity/export attestations, account permissions, and downloading key material. Stop at those steps and give the owner an exact continuation checklist.

## Android upload-key creation and custody

- Before generating a key, look for an existing app-specific upload keystore (e.g. `~/.local/share/<app-slug>/signing/upload-key.p12`) and its OS credential-store entry (e.g. macOS Keychain service `<package-name>.upload-signing`). Never reuse `~/.android/debug.keystore` or a different app's keystore. Do not replace an existing Play upload key without an explicit key-rotation plan.
- If none exists, generate one dedicated upload key. Prefer PKCS#12 for new keys, use a high-entropy password, pass `-storetype PKCS12` explicitly, and use `keytool`'s protected password-file options so secrets do not appear in command arguments:

  ```sh
  umask 077
  keytool -genkeypair \
    -keystore "$PRIVATE_KEY_DIR/upload-key.p12" -storetype PKCS12 \
    -alias "$UPLOAD_KEY_ALIAS" -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=App Upload" \
    -storepass:file "$PRIVATE_TEMP/password" \
    -keypass:file "$PRIVATE_TEMP/password" -noprompt
  ```

  For PKCS#12, keep the private-key and store passwords the same unless the exact JDK/Gradle setup has been verified with separate passwords. Create the durable file outside the repository with owner-only permissions. Store the password in the OS credential manager, not in a persistent plaintext file. Keep any password file in a `mktemp -d` directory with an `EXIT` cleanup trap only while configuring secrets.
- Verify the actual key with `keytool -list -v -keystore "$KEYSTORE" -storetype PKCS12 -storepass:file "$PRIVATE_TEMP/password"`. Confirm the alias and `PrivateKeyEntry`, record the non-secret SHA-256 certificate fingerprint, and confirm private-key access. Do not print the password or private-key contents.
- Keep the encrypted keystore in an app-specific protected local directory and make a second encrypted backup in the user's chosen offline backup location. A GitHub Actions secret is not a recoverable backup because GitHub will not return its value after storage.
- Create the GitHub environment and upload all 4 signing secrets via stdin (never pass secrets as `--body` arguments or print them):

  ```sh
  gh api --method PUT repos/OWNER/REPO/environments/android-internal-testing
  gh variable set <APP>_RELEASE_ACTORS --repo OWNER/REPO --body '["<github-username>"]'

  base64 < "$KEYSTORE" | tr -d '\n' | gh secret set <APP>_UPLOAD_KEYSTORE_BASE64 --repo OWNER/REPO --env android-internal-testing
  gh secret set <APP>_UPLOAD_STORE_PASSWORD --repo OWNER/REPO --env android-internal-testing < "$PRIVATE_TEMP/password"
  gh secret set <APP>_UPLOAD_KEY_PASSWORD --repo OWNER/REPO --env android-internal-testing < "$PRIVATE_TEMP/password"
  printf %s "$UPLOAD_KEY_ALIAS" | gh secret set <APP>_UPLOAD_KEY_ALIAS --repo OWNER/REPO --env android-internal-testing
  ```

  Replace `<APP>` with the repository's project-specific secret prefix. On macOS, `security find-generic-password -w` may open a Keychain authorization prompt when called by a new process; notify the owner to approve the app-specific prompt instead of waiting silently.
- Verify only the configured secret names and variable with `gh secret list --repo OWNER/REPO --env android-internal-testing` and `gh variable list --repo OWNER/REPO`.

## Initial upload and testing track

- The first app bundle may need an owner-uploaded release in Play Console before API-based uploads work.
- A manual initial Internal release and later API-based Internal releases are compatible. A successful manual upload does **not** mean the GitHub workflow is ready: verify the workflow is on `main`, the environment + upload-signing secrets + actor allowlist exist, a live `build_verify` run passes on GitHub Actions, and `<APP>_PLAY_SERVICE_ACCOUNT_JSON` is configured before claiming automated publishing is ready.
- For Internal-only requests, hard-code the publishing destination to `internal`; do not expose a track input or permissions for any other release track.
- On the Internal testing page, inspect whether an appropriate tester email list already exists and select it rather than creating a duplicate list. When reviewing an uploaded bundle, verify version code, version name, minimum API, and target API before rollout, and confirm the track shows **Available to internal testers** after rollout.
- Before declaring setup complete, verify the repository workflow, configured secret/variable names, app record, initial upload state, and the exact manual dispatch command the owner will trigger. Do not perform a Play publish unless the user explicitly asks for that release.
