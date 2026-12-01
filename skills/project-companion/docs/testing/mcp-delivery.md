# Two-chat MCP delivery test

This local test isolates one Codex chat on each Companion edition:

| Display name | Edition | Stable chat ID | Fixture |
| --- | --- | --- | --- |
| `PC-MCP` | Regular MCP | `pc-mcp-chat` | `~/src/PC-MCP` |
| `PC-EXPERIMENTAL-MCP` | Experimental MCP | `pc-experimental-mcp-chat` | `~/src/PC-EXPERIMENTAL-MCP` |

Each fixture has one `ARCHITECTURE.md` and one PNG under `screenshots/`. Both are separate local Git repositories. Each edition’s access policy allows only its own fixture/chat pair.

## Client setup

`scripts/pc-codex-test-client.sh` starts a persistent Codex CLI thread with a one-process MCP configuration override. It does not add either endpoint to the user-wide Codex configuration. The registered wake command resumes that exact thread, calls `read_guidance`, acknowledges the message, and publishes its short result.

Initialize each fixture once with the edition’s current loopback MCP endpoint and the `projectId`/`sessionId` returned by registration. The server prints its dynamically selected regular and experimental ports at startup. The test client records each Codex thread ID under `~/.codex/project_companion_test/` so subsequent wake commands resume that exact test chat.

Example setup (replace the endpoint port with the listener port printed by the current server process):

```sh
./scripts/pc-codex-test-client.sh init regular pc-mcp-chat "$HOME/src/PC-MCP" http://127.0.0.1:62127/mcp pc-mcp a197f8c40ed5
./scripts/pc-codex-test-client.sh init experimental pc-experimental-mcp-chat "$HOME/src/PC-EXPERIMENTAL-MCP" http://127.0.0.1:62128/mcp pc-experimental-mcp 52d41fac43d5
```

The web API message routes are `/api/project/pc-mcp/guidance/a197f8c40ed5` and `/experimental/api/project/pc-experimental-mcp/guidance/52d41fac43d5`. A JSON body with `text` and `category: "guidance"` is enough to queue and wake a fixture. `/api/stats` combines both editions; the UI pages are `/` and `/experimental`.

## Acceptance checks

- `/api/stats` reports exactly these two registered chats, with each on its own edition and `nextPollAfterMs: 0`.
- Posting Guidance to `/api/project/pc-mcp/guidance/a197f8c40ed5` wakes only `PC-MCP`; posting to `/experimental/api/project/pc-experimental-mcp/guidance/52d41fac43d5` wakes only `PC-EXPERIMENTAL-MCP`.
- Each wake reads and acknowledges the queued message, then publishes a result. The sample asks each chat to echo its timestamp so receipt can be checked without interpretation.
- A server restart queues a restart notice for each fixture after the edition listeners bind; both wake commands reconnect to the new loopback MCP ports and publish results.
- The request log records the queue, wake attempt, MCP read, acknowledgement, and result for each ID in `~/.codex/project_companion/logs/mcp-events.jsonl` and `~/.codex/project_companion_trial/logs/mcp-events.jsonl`. It omits message contents.

No periodic MCP polling is required for chats with a registered wake command. They read on a new chat turn or after an explicit reconnect. A host without a wake command retains the exponential polling fallback.

## Verified run

On 2026-11-29, both editions answered multiple timestamped messages after randomized gaps. On the final run, regular MCP acknowledged and answered in about 7.0 seconds; experimental MCP did so in about 9.8 seconds. After a server restart, both acknowledged and answered their restart notice. Their read responses advertised `next_poll_after_ms: 0`, and the dashboard showed “Polling off · command starts a chat turn” and “Next poll · Disabled.”

The GUI-only run later sent 12 messages across a controlled restart: 6/6 succeeded on each edition, with measured averages of 24.0 seconds (regular) and 22.5 seconds (experimental). The latency gap is small and reversed relative to the earlier harness run. These runs show equal delivery reliability in this sample, not a meaningful performance winner. Per-chat model token usage was not recorded. Both editions currently use the same Rust MCP service implementation and `rmcp` Streamable HTTP transport; the experimental edition mainly selects a separate path, listener, and data store. Keep both for the planned Antigravity compatibility test, then reconsider whether the second edition adds value.
