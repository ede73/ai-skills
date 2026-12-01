#!/bin/bash
set -euo pipefail

# Isolated Codex client used only by the PC-MCP / PC-EXPERIMENTAL-MCP test
# fixtures. MCP configuration is passed as a one-process CLI override and is
# never written to ~/.codex/config.toml.

mode=${1:?mode required: init or wake}
edition=${2:?edition required: regular or experimental}
chat_id=${3:?stable test chat ID required}
project_root=${4:?fixture root required}
mcp_endpoint=${5:?MCP endpoint required}
project_id=${6:?Companion project ID required}
session_id=${7:?Companion session ID required}

case "$edition" in
  regular|experimental) ;;
  *) echo "Unsupported edition: $edition" >&2; exit 2 ;;
esac

state_dir="$HOME/.codex/project_companion_test/$chat_id"
mkdir -p "$state_dir"
thread_file="$state_dir/codex-thread-id"
config=(
  -c "mcp_servers.pc_test.url=\"$mcp_endpoint\""
  -c 'mcp_servers.pc_test.enabled=true'
  -c 'mcp_servers.pc_test.required=true'
  -c 'mcp_servers.pc_test.startup_timeout_sec=10'
  -c 'mcp_servers.pc_test.tool_timeout_sec=30'
  -c 'mcp_servers.pc_test.default_tools_approval_mode="approve"'
  -c 'mcp_servers.pc_test.enabled_tools=["register_context","read_guidance","publish_result"]'
)

if [[ "$mode" == init ]]; then
  prompt=$(cat <<EOF
Connect to the isolated Project Companion test endpoint using only the pc_test MCP server.
Register this chat with register_context using project_root="$project_root", chat_id="$chat_id", label="$edition test chat", wake_supported=true, and wake_command with program="/Users/ede/src/project-companion/scripts/pc-codex-test-client.sh" and args=["wake", "$edition", "$chat_id", "{project_root}", "{mcp_endpoint}", "{project_id}", "{session_id}"]. Then call read_guidance with the exact project_id="$project_id" and session_id="$session_id". The project_id is the lowercase repository ID, not the displayed name. Acknowledge any returned IDs with a second read_guidance call. Do not poll, call other tools, modify files, or register any other project/chat. Return a brief registration confirmation.
EOF
)
  output="$state_dir/init-$RANDOM.jsonl"
  error="$state_dir/init-$RANDOM.stderr"
  if ! codex exec --json --color never -C "$project_root" -s read-only "${config[@]}" "$prompt" >"$output" 2>"$error"; then
    echo "Codex init failed; inspect the isolated test client stderr file under $state_dir." >&2
    exit 1
  fi
  python3 - "$output" "$thread_file" <<'PY'
import json, pathlib, sys
source, destination = map(pathlib.Path, sys.argv[1:])
thread_id = None
for line in source.read_text().splitlines():
    try:
        event = json.loads(line)
    except json.JSONDecodeError:
        continue
    if event.get("type") == "thread.started":
        thread_id = event.get("thread_id")
        break
if not thread_id:
    raise SystemExit("Codex output had no thread.started event")
destination.write_text(thread_id + "\n")
print(thread_id)
PY
elif [[ "$mode" == wake ]]; then
  [[ -s "$thread_file" ]] || { echo "No persistent Codex test chat found for $chat_id" >&2; exit 3; }
  thread_id=$(cat "$thread_file")
  prompt=$(cat <<EOF
Companion has woken this exact test chat because Guidance was queued or the server restarted. This is a fresh MCP connection. Using only pc_test MCP, first call register_context with project_root="$project_root", chat_id="$chat_id", label="$edition test chat", wake_supported=true, and wake_command with program="/Users/ede/src/project-companion/scripts/pc-codex-test-client.sh" and args=["wake", "$edition", "$chat_id", "{project_root}", "{mcp_endpoint}", "{project_id}", "{session_id}"]. Then call read_guidance for the exact project_id="$project_id" and session_id="$session_id". If it returns Guidance, acknowledge those exact IDs with read_guidance, then answer each user message briefly and publish one concise answer using publish_result. For a message asking what time it is in HH:MM:SS form, repeat the timestamp supplied in that message. Do not poll, call other tools, access other projects, or modify files. If no Guidance is pending, report that in one short result.
EOF
)
  output="$state_dir/wake-$(date +%s)-$RANDOM.jsonl"
  error="${output%.jsonl}.stderr"
  if ! codex exec resume --json "${config[@]}" "$thread_id" "$prompt" >"$output" 2>"$error"; then
    echo "Codex wake failed for $chat_id; inspect the isolated test client stderr file under $state_dir." >&2
    exit 1
  fi
else
  echo "Unsupported mode: $mode" >&2
  exit 2
fi
