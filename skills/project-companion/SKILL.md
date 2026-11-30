---
name: project-companion
description: Use the local Project Companion dashboard to register a project chat, read project documents and screenshots, and receive or send project guidance. Use only when the user asks to use Project Companion or its dashboard.
metadata:
  short-description: Project dashboard and guidance
---

# Project Companion

Project Companion is an optional local service for project documents, UI evidence, prioritized requests, and chat guidance. The dashboard is served on port `16820`; MCP endpoints are loopback-only on ports reported by the running service. The dashboard may listen on the LAN so the owner can use another device. The service has no login or token, so keep it on a private LAN and never expose it through public port forwarding.

## Service lifecycle

The shared launcher is `scripts/project-companion.sh` inside this skill's installed folder. It builds the Rust service into `${CODEX_HOME:-$HOME/.codex}/project_companion/target` and stores runtime data outside repositories.

```sh
"<skill-directory>/scripts/project-companion.sh" status
"<skill-directory>/scripts/project-companion.sh" start
"<skill-directory>/scripts/project-companion.sh" stop
```

Use `status` to inspect it. Start or restart it only when the user asks or the task explicitly authorizes that action. Never restart a service after the user has stopped it. Use the shared launcher, not a per-chat server process; its lock makes simultaneous starts converge on one process. If the service is unavailable, continue useful work without it and report the limitation.

**Do not make Project Companion a required dependency of a Codex chat.** In Codex MCP configuration, leave `mcp_servers.<id>.required` unset or set it to `false`; never set it to `true`. A required server that cannot initialize makes Codex startup or resume fail. Do not write Project Companion MCP endpoints into global or project Codex configuration unless the user explicitly asks. Keep test IDs, ports, and local endpoints out of shared skill files.

## Register and read guidance

Use MCP only when the user asks to connect this chat or the active task requires it. Connect to the MCP endpoint reported by the service, not the dashboard URL. Register the active repository root and a stable ID unique to this chat (prefer the host's native chat/thread ID). Reuse the same ID after reconnects; never identify a chat only by repository path. Include `thread_id` when the host provides it, and declare wake support only when an exact-chat wake mechanism has been verified.

After each MCP initialization or reconnection, call `register_context`, then `read_guidance`. Also read relevant guidance at the beginning of a later user turn. Process pending guidance before answering. If a transport error, expired session, or server restart breaks the connection, reconnect to the same endpoint, initialize a fresh MCP session, re-register with the same chat ID and repository root, then read guidance before retrying. Do not discard queued messages.

Do not claim that MCP notifications wake an idle host: notifications require an active supported connection, and host wake behavior varies. Use a registered exact-chat wake command only after verifying it. Otherwise follow the server's returned polling interval when the host can schedule it; do not invent background polling or claim the chat is reachable while idle.

Available tools include `register_context`, `list_contexts`, `read_guidance`, `send_guidance`, `publish_result`, `list_project_documents`, `get_project_documents`, `list_ui_screenshots`, and `get_ui_screenshot`. Request only documents relevant to the current task. Publish one concise completed result when agent updates are enabled; never publish reasoning, progress chatter, or tool output. User guidance remains actionable regardless of the update preference.

## Project files and dashboard

- Architecture documents and screenshots belong in the registered repository. Do not copy them into runtime storage. Keep a concise, commit-ready `ARCHITECTURE.md` at the repository root when the project needs one.
- The Architecture view lists a curated set of important Markdown files. Ask for only the relevant documents.
- The UI Design view lists existing screenshot evidence. Inspect the selected image and its annotation coordinates when guidance refers to a marked area. Do not inspect private data folders.
- The TODO view is backed by `~/.codex/project_todo/<project-key>/todo.md`. Record each requested work item and its acceptance criteria; mark it done only after implementation and required verification.
- Guidance is scoped to a project chat/session. Multiple browser clients share the conversation. A sent message is not proof of delivery: the chat must read and acknowledge it. The service keeps runtime registry and inbox data outside source repositories.

For other MCP clients, use their documented HTTP transport configuration and the service's reported endpoint. Do not assume that support for tool/function calls implies native remote MCP support. Do not create global instructions or connect other chats unless the user asks.
