# AI Skills

Reusable agent skills live in `skills/`. Shared executable programs used by one or more skills live in `programs/`.

## Make the skills available to Codex

After cloning this repository, run:

```sh
./scripts/link-codex-global-skills.sh
```

This creates `~/.agents/skills/ai-skills` as a symlink to this clone's `skills/` folder. Codex discovers skills nested under that link, including skills added to the repository later.

The script leaves the rest of `~/.agents/skills` and `~/.codex/skills` alone. Skills you create beside the `ai-skills` link stay local; only folders inside this repository's `skills/` folder are shared through the link.

## Install the shared resource coordinator

The resource coordinator reserves user-declared physical devices and equipment across Codex and Claude chats. Builds and generic machine capacity are not shared resources and do not use leases. Sustained physical-device sessions use leases; brief ADB commands do not. App installs, file transfers, screenshots, and pairing/status checks run immediately, even when a device has an active session lease. Install its skill links and add/update the routing note in both global agent instruction files with:

```sh
./skills/resource-coordinator/scripts/install-global.sh
```

Its inventory and live reservations are stored outside this repository under `~/.local/share/resource-coordinator/` by default, so availability can be changed without editing a skill. Use the skill's `register` command to add or update resources the user reports.
