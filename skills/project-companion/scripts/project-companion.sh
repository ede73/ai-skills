#!/bin/sh
set -eu
SKILL_DIR=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
RUST_DIR="$SKILL_DIR/rust"
DATA_DIR="${CODEX_HOME:-$HOME/.codex}/project_companion"
EXPERIMENTAL_DATA_DIR="${PROJECT_COMPANION_EXPERIMENTAL_DATA_DIR:-${CODEX_HOME:-$HOME/.codex}/project_companion_trial}"
BIN="$DATA_DIR/target/release/project-companion"
PORT=${PORT:-16820}
HOST=127.0.0.1
URL="http://$HOST:$PORT"
command=${1:-help}
shift || true
root=
label=
chat_id=${CODEX_CHAT_ID:-}
session_key=${CODEX_THREAD_ID:-${CODEX_SESSION_ID:-}}
thread_id=${CODEX_THREAD_ID:-}
while [ "$#" -gt 0 ]; do
  case "$1" in
    --project-root) root=$2; shift 2;;
    --label) label=$2; shift 2;;
    --chat-id) chat_id=$2; shift 2;;
    --session-key) session_key=$2; shift 2;;
    --thread-id) thread_id=$2; shift 2;;
    --port) PORT=$2; URL="http://$HOST:$PORT"; shift 2;;
    *) echo "Unknown option: $1" >&2; exit 2;;
  esac
done
health() { curl --silent --fail "$URL/api/health" >/dev/null 2>&1; }
case "$command" in
  start)
    mkdir -p "$DATA_DIR"
    /usr/bin/lockf -k -t 120 "$DATA_DIR/start.lock" "$0" _start_locked --port "$PORT"
    ;;
  _start_locked)
    if health; then echo "Project Companion already running at http://$(ipconfig getifaddr en1 2>/dev/null || ipconfig getifaddr en0 2>/dev/null || echo 127.0.0.1):$PORT"; exit 0; fi
    if [ ! -x "$BIN" ] || [ "$RUST_DIR/src/main.rs" -nt "$BIN" ] || [ "$RUST_DIR/Cargo.toml" -nt "$BIN" ] || [ "$RUST_DIR/Cargo.lock" -nt "$BIN" ]; then
      CARGO_TARGET_DIR="$DATA_DIR/target" cargo build --release --manifest-path "$RUST_DIR/Cargo.toml"
    fi
    PROJECT_COMPANION_ASSETS="$SKILL_DIR/assets" nohup "$BIN" --lan --port "$PORT" --experimental-data-dir "$EXPERIMENTAL_DATA_DIR" >>"$DATA_DIR/server.log" 2>&1 </dev/null &
    i=0; until health; do i=$((i+1)); [ "$i" -lt 100 ] || { echo "Project Companion failed to start on port $PORT" >&2; exit 1; }; sleep 0.1; done
    echo "Project Companion listening at http://$(ipconfig getifaddr en1 2>/dev/null || ipconfig getifaddr en0 2>/dev/null || echo 127.0.0.1):$PORT"
    ;;
  status) if health; then curl --silent "$URL/api/health"; echo; else echo "Project Companion is not running."; exit 1; fi ;;
  stop) if health; then curl --silent -X POST "$URL/api/shutdown" >/dev/null; echo "Project Companion stopped."; else echo "Project Companion is not running."; fi ;;
  register)
    [ -n "$root" ] || { echo "register requires --project-root PATH" >&2; exit 2; }
    "$0" start --port "$PORT" >/dev/null
    ROOT="$root" LABEL="$label" CHAT_ID="$chat_id" SESSION_KEY="$session_key" THREAD_ID="$thread_id" PORT="$PORT" python3 - <<'PY'
import json, os, urllib.request
body={"project_root":os.environ["ROOT"],"label":os.environ.get("LABEL") or None,"chat_id":os.environ.get("CHAT_ID") or None,"session_key":os.environ.get("SESSION_KEY") or None,"thread_id":os.environ.get("THREAD_ID") or None}
req=urllib.request.Request(f"http://127.0.0.1:{os.environ['PORT']}/api/register",data=json.dumps(body).encode(),headers={"Content-Type":"application/json"},method="POST")
with urllib.request.urlopen(req) as r: data=json.load(r)
p,s=data["project"],data["session"]
import subprocess
ip=subprocess.run(["ipconfig","getifaddr","en1"],capture_output=True,text=True).stdout.strip() or subprocess.run(["ipconfig","getifaddr","en0"],capture_output=True,text=True).stdout.strip() or "127.0.0.1"
print(f"Registered {p['name']} / {s['label']} ({s['id']})")
print(f"Dashboard: http://{ip}:{os.environ['PORT']}/#{p['id']}/{s['id']}/architecture")
print("MCP endpoints are loopback-only with randomized ports; see the active server's startup output.")
PY
    ;;
  read-inbox)
    [ -n "$root" ] || { echo "read-inbox requires --project-root PATH" >&2; exit 2; }
    ROOT="$root" CHAT_ID="$chat_id" SESSION_KEY="$session_key" python3 - <<'PY'
import hashlib,json,os,pathlib,subprocess
root=str(pathlib.Path(os.environ["ROOT"]).resolve());key=os.environ.get("CHAT_ID") or os.environ.get("SESSION_KEY")
if not key: raise SystemExit("read-inbox requires a stable --chat-id, --session-key, or CODEX_THREAD_ID/CODEX_SESSION_ID")
sid=hashlib.sha256(key.encode()).hexdigest()[:12]
remote=subprocess.run(["git","-C",root,"remote","get-url","origin"],capture_output=True,text=True).stdout.strip();name=pathlib.Path(root).name;parts=remote.removesuffix(".git").replace(":","/").split("/");project_id=(parts[-2]+"-"+parts[-1]).lower() if len(parts)>1 else name.lower()
file=pathlib.Path.home()/".codex/project_companion/projects"/project_id/"sessions"/sid/"guidance.jsonl"
items=[]
if file.exists():
 lines=file.read_text().splitlines();out=[]
 for line in lines:
  try:
   item=json.loads(line)
   if item.get("status")!="handled": print(f"\n[{item.get('category','guidance')} · {item.get('created_at','')}]\n{item.get('text','')}\n")
   if item.get("status")=="new": item["status"]="handled"
   out.append(json.dumps(item))
  except Exception: out.append(line)
 file.write_text("\n".join(out)+"\n")
else: print("No new project guidance.")
PY
    ;;
  *) echo "Usage: $0 {start|status|stop|register --project-root PATH [--label LABEL] [--chat-id ID] [--session-key KEY]|read-inbox --project-root PATH [--chat-id ID] [--session-key KEY]}"; exit 2;;
esac
