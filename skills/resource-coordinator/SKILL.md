---
name: resource-coordinator
description: Coordinate user-declared shared hardware, devices, and simulators across agent chats. Use before sustained work that could conflict with a shared physical resource.
metadata:
  short-description: Coordinate user-declared shared devices
---

# Resource coordinator

Coordinate access to user-declared physical resources shared by Codex, Claude, and other local agent chats. Resource names and types come from the user's current inventory; do not assume a fixed device list.

Builds are not shared resources. Never register or reserve Gradle builds, build scripts, general CPU/RAM, or generic machine capacity based on an agent's estimate or an old inventory entry. Run builds without a coordinator lease unless the user explicitly identifies a particular machine/build capacity as a shared resource and asks to coordinate it. Do not recreate the removed `heavy-build` resource.

## One-shot operations: run immediately

These short operations do not reserve a device and must not wait for another chat's device lease:

- ADB Wi-Fi pairing or connection checks (`adb pair`, `adb connect`, `adb devices`, `adb get-state`)
- App installation (`adb install`, `adb install-multiple`)
- File transfer (`adb push`, `adb pull`)
- One-shot screenshot capture (for example, `adb exec-out screencap -p`)
- Other short, bounded read-only ADB queries, or a single action the user explicitly requested

Run them as soon as the user requests them, even if a sustained session has a lease on that device. Address the intended device by its exact serial when available. Do not inspect the coordinator inventory, acquire a lease, ask to wait, or block these commands because of a device reservation. Do not infer that another quick but unlisted state-changing command is safe; it must be explicitly requested by the user. A continuous operation such as UI automation, live mirroring, streaming logs, flashing, or a long test session is not one-shot and should be coordinated.

## Before sustained resource use

1. Inspect the current inventory and active reservations:

   ```sh
   python3 "<skill-directory>/scripts/resource_coordinator.py" list
   ```

2. Match the requested work to inventory entries by name, description, and constraints. If no suitable entry exists, ask the user what should be registered; do not infer that an unlisted device is free. If the user describes new or changed resources, register/update them with `register` and report the resulting inventory.
3. Reserve all needed resources in one `acquire` command before launching or starting sustained work. Include a concise owner (chat/task identifier) and purpose. The command succeeds only if every requested capacity is available. If it fails, explain the genuine conflict and either wait, use a user-approved alternative, or ask the user; do not take over another reservation. This reservation workflow does not apply to the one-shot ADB operations above.
4. Renew a reservation only while the task is actively using the resource. Release it as soon as active use stops, including when work fails or is cancelled. Never hold or renew a lease while waiting for approval, waiting to start, or between separate tasks.

Use coordination for sustained exclusive use of user-declared physical resources (for example, extended device testing, emulator use, mirrored-phone control, or reader use). Reserve only for the period actually needed. Read-only inspection and the listed one-shot ADB operations do not need a reservation.

## Commands

```sh
python3 "<skill-directory>/scripts/resource_coordinator.py" list
python3 "<skill-directory>/scripts/resource_coordinator.py" register --id ID --name NAME --capacity 1 --unit slot --description DESCRIPTION
python3 "<skill-directory>/scripts/resource_coordinator.py" acquire --resource ID=1 --owner CHAT_OR_TASK --purpose PURPOSE [--resource OTHER_ID=1] [--ttl-minutes 30]
python3 "<skill-directory>/scripts/resource_coordinator.py" heartbeat --lease LEASE_ID --owner CHAT_OR_TASK [--ttl-minutes 30]
python3 "<skill-directory>/scripts/resource_coordinator.py" release --lease LEASE_ID --owner CHAT_OR_TASK
python3 "<skill-directory>/scripts/resource_coordinator.py" remove --id ID
```

`register` is an upsert for user-confirmed inventory. Capacity and demand are integer units; a resource with capacity `1` is exclusive, while larger capacities allow compatible concurrent use. Do not reduce capacity below currently reserved units. `remove` refuses to remove a resource while it has an active reservation. State is shared in `~/.local/share/resource-coordinator/` by default; set `RESOURCE_COORDINATOR_HOME` only when the user wants a different shared location.

Reservations expire automatically if a chat disappears. The default lease lasts 30 minutes. Use a longer duration only when active resource use is expected to continue, and heartbeat only while that use continues. An expired lease is not evidence that a device is physically free if a process or app may still be using it: inspect actual device/process state before reusing it.
