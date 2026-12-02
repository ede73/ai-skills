#!/usr/bin/env python3
"""Coordinate user-defined shared resource capacity across local agent chats."""

from __future__ import annotations

import argparse
import fcntl
import json
import os
import re
import sys
import tempfile
import uuid
from contextlib import contextmanager
from datetime import datetime, timedelta, timezone
from pathlib import Path


def utc_now() -> datetime:
    return datetime.now(timezone.utc)


def timestamp(value: datetime) -> str:
    return value.isoformat(timespec="seconds").replace("+00:00", "Z")


def parse_timestamp(value: str) -> datetime:
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def state_dir() -> Path:
    override = os.environ.get("RESOURCE_COORDINATOR_HOME")
    return Path(override).expanduser() if override else Path.home() / ".local/share/resource-coordinator"


@contextmanager
def locked_state():
    directory = state_dir()
    directory.mkdir(parents=True, exist_ok=True)
    lock_path = directory / "state.lock"
    state_path = directory / "state.json"
    with lock_path.open("a+") as lock_file:
        fcntl.flock(lock_file.fileno(), fcntl.LOCK_EX)
        if state_path.exists():
            try:
                state = json.loads(state_path.read_text(encoding="utf-8"))
            except (json.JSONDecodeError, OSError) as exc:
                raise RuntimeError(f"Cannot read coordinator state at {state_path}: {exc}") from exc
        else:
            state = {"schema_version": 1, "resources": {}, "leases": {}}
        if state.get("schema_version") != 1 or not isinstance(state.get("resources"), dict) or not isinstance(state.get("leases"), dict):
            raise RuntimeError(f"Unsupported or malformed coordinator state at {state_path}")
        changed = purge_expired(state)
        try:
            yield state, changed
        finally:
            # Every successful command persists expired-lease cleanup and its own edits.
            write_state(state_path, state)
            fcntl.flock(lock_file.fileno(), fcntl.LOCK_UN)


def write_state(path: Path, state: dict) -> None:
    fd, temp_name = tempfile.mkstemp(prefix="state-", suffix=".json", dir=path.parent)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as stream:
            json.dump(state, stream, indent=2, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temp_name, path)
    finally:
        if os.path.exists(temp_name):
            os.unlink(temp_name)


def purge_expired(state: dict) -> bool:
    now = utc_now()
    expired = [lease_id for lease_id, lease in state["leases"].items() if parse_timestamp(lease["expires_at"]) <= now]
    for lease_id in expired:
        del state["leases"][lease_id]
    return bool(expired)


def validate_id(value: str) -> str:
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,79}", value):
        raise ValueError("IDs must be 1-80 characters: letters, numbers, dot, underscore, or hyphen")
    return value


def demand_map(items: list[str]) -> dict[str, int]:
    result: dict[str, int] = {}
    for item in items:
        try:
            resource_id, raw_units = item.rsplit("=", 1)
            units = int(raw_units)
        except (ValueError, TypeError) as exc:
            raise ValueError(f"Invalid resource demand {item!r}; use ID=UNITS") from exc
        validate_id(resource_id)
        if units < 1:
            raise ValueError("Resource demand must be at least one unit")
        result[resource_id] = result.get(resource_id, 0) + units
    return result


def used_capacity(state: dict, resource_id: str) -> int:
    return sum(lease["resources"].get(resource_id, 0) for lease in state["leases"].values())


def emit(value: object) -> None:
    print(json.dumps(value, indent=2, sort_keys=True))


def command_list(_args: argparse.Namespace) -> None:
    with locked_state() as (state, _changed):
        resources = []
        for resource_id, resource in sorted(state["resources"].items()):
            used = used_capacity(state, resource_id)
            resources.append({**resource, "id": resource_id, "used": used, "available": resource["capacity"] - used})
        emit({"inventory_file": str(state_dir() / "state.json"), "resources": resources, "leases": state["leases"]})


def command_register(args: argparse.Namespace) -> None:
    resource_id = validate_id(args.id)
    if args.capacity < 1:
        raise ValueError("Capacity must be at least one unit")
    definition = " ".join((resource_id, args.name, args.description)).lower()
    prohibited_compute = re.search(
        r"\b(gradle|build(?:s|ing)?|compile(?:r|rs)?|cpu|ram)\b|"
        r"\bmachine\s+capacity\b|\bmemory[- ](?:heavy|capacity|slot)\b",
        definition,
    )
    if prohibited_compute:
        raise ValueError(
            "Build and generic machine-capacity reservations are disabled; "
            "register user-declared physical devices or equipment instead"
        )
    with locked_state() as (state, _changed):
        current_use = used_capacity(state, resource_id)
        if args.capacity < current_use:
            raise ValueError(f"Cannot set capacity to {args.capacity}; {current_use} unit(s) are currently reserved")
        state["resources"][resource_id] = {
            "name": args.name,
            "capacity": args.capacity,
            "unit": args.unit,
            "description": args.description,
        }
        emit({"registered": resource_id, "resource": state["resources"][resource_id]})


def command_remove(args: argparse.Namespace) -> None:
    resource_id = validate_id(args.id)
    with locked_state() as (state, _changed):
        if resource_id not in state["resources"]:
            raise ValueError(f"Unknown resource: {resource_id}")
        current_use = used_capacity(state, resource_id)
        if current_use:
            raise ValueError(f"Cannot remove {resource_id}; {current_use} unit(s) are reserved")
        del state["resources"][resource_id]
        emit({"removed": resource_id})


def command_acquire(args: argparse.Namespace) -> None:
    demands = demand_map(args.resource)
    if not demands:
        raise ValueError("Specify at least one --resource ID=UNITS")
    if args.ttl_minutes < 1:
        raise ValueError("Lease duration must be at least one minute")
    with locked_state() as (state, _changed):
        missing = [resource_id for resource_id in demands if resource_id not in state["resources"]]
        if missing:
            raise ValueError("Unknown resource(s): " + ", ".join(sorted(missing)) + "; inspect inventory and ask the user before registering new hardware")
        conflicts = []
        for resource_id, requested in demands.items():
            resource = state["resources"][resource_id]
            used = used_capacity(state, resource_id)
            if used + requested > resource["capacity"]:
                conflicts.append({"id": resource_id, "name": resource["name"], "requested": requested, "used": used, "capacity": resource["capacity"]})
        if conflicts:
            raise RuntimeError("Resource unavailable; no reservation made. Conflicts: " + json.dumps(conflicts, sort_keys=True))
        lease_id = uuid.uuid4().hex[:12]
        now = utc_now()
        lease = {
            "owner": args.owner,
            "purpose": args.purpose,
            "resources": demands,
            "acquired_at": timestamp(now),
            "expires_at": timestamp(now + timedelta(minutes=args.ttl_minutes)),
        }
        state["leases"][lease_id] = lease
        emit({"lease_id": lease_id, **lease})


def command_heartbeat(args: argparse.Namespace) -> None:
    if args.ttl_minutes < 1:
        raise ValueError("Lease duration must be at least one minute")
    with locked_state() as (state, _changed):
        lease = state["leases"].get(args.lease)
        if lease is None:
            raise ValueError("Lease is missing or expired; acquire resources again before continuing")
        if lease["owner"] != args.owner:
            raise ValueError("Lease owner does not match; refusing to renew another task's reservation")
        lease["expires_at"] = timestamp(utc_now() + timedelta(minutes=args.ttl_minutes))
        emit({"lease_id": args.lease, **lease})


def command_release(args: argparse.Namespace) -> None:
    with locked_state() as (state, _changed):
        lease = state["leases"].get(args.lease)
        if lease is None:
            emit({"released": args.lease, "already_absent": True})
            return
        if lease["owner"] != args.owner:
            raise ValueError("Lease owner does not match; refusing to release another task's reservation")
        del state["leases"][args.lease]
        emit({"released": args.lease})


def parser() -> argparse.ArgumentParser:
    root = argparse.ArgumentParser(description=__doc__)
    commands = root.add_subparsers(dest="command", required=True)
    commands.add_parser("list", help="show inventory and active reservations").set_defaults(run=command_list)

    register = commands.add_parser("register", help="add or update a user-confirmed resource")
    register.add_argument("--id", required=True)
    register.add_argument("--name", required=True)
    register.add_argument("--capacity", type=int, required=True)
    register.add_argument("--unit", default="slot")
    register.add_argument("--description", required=True)
    register.set_defaults(run=command_register)

    remove = commands.add_parser("remove", help="remove an unused resource")
    remove.add_argument("--id", required=True)
    remove.set_defaults(run=command_remove)

    acquire = commands.add_parser("acquire", help="atomically reserve one or more resources")
    acquire.add_argument("--resource", action="append", default=[], metavar="ID=UNITS")
    acquire.add_argument("--owner", required=True)
    acquire.add_argument("--purpose", required=True)
    acquire.add_argument("--ttl-minutes", type=int, default=30)
    acquire.set_defaults(run=command_acquire)

    heartbeat = commands.add_parser("heartbeat", help="extend a lease owned by this task")
    heartbeat.add_argument("--lease", required=True)
    heartbeat.add_argument("--owner", required=True)
    heartbeat.add_argument("--ttl-minutes", type=int, default=30)
    heartbeat.set_defaults(run=command_heartbeat)

    release = commands.add_parser("release", help="release a lease owned by this task")
    release.add_argument("--lease", required=True)
    release.add_argument("--owner", required=True)
    release.set_defaults(run=command_release)
    return root


def main() -> int:
    args = parser().parse_args()
    try:
        args.run(args)
        return 0
    except (OSError, ValueError, RuntimeError) as exc:
        print(f"resource-coordinator: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
