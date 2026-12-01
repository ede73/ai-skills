# Project Companion architecture

## Guidance delivery

The web dashboard submits Guidance to the Project Companion service. The service validates the target project and chat, assigns a stable message ID, and durably appends the message to that chat's inbox before attempting delivery. Enqueuing Guidance is independent of the delivery transport.

```mermaid
flowchart LR
  UI[Web dashboard] -->|submit| SVC[Companion service]
  SVC -->|durable append| Q[(Per-chat Guidance inbox)]
  Q --> D[Delivery dispatcher]
  D -->|priority 1: live MCP event| MCP[Connected MCP peer]
  D -->|priority 2: declared exact-chat wake| HOST[Host wake adapter]
  D -->|priority 3: on next host request / safety poll| READ[read_guidance]
  MCP --> READ
  HOST --> READ
  READ --> AGENT[Agent receives Guidance]
  AGENT -->|read_guidance(acknowledged_message_ids)| Q
  AGENT --> PROCESS[Agent processes Guidance]
  PROCESS -->|concise result| Q
  Q -->|WebSocket broadcast| UI
```

### Queue and acknowledgements

- The per-chat inbox is the source of truth. A message remains `new` until the agent receives the `read_guidance` result and calls `read_guidance` again with its ID in `acknowledged_message_ids`. The acknowledgement is stored separately from the immutable inbox entry. Sending a notification, starting a command, or opening a connection is not an acknowledgement.
- Each message ID is stable and makes retries idempotent. The service can retry delivery without duplicating the Guidance item.
- `read_guidance` returns all unacknowledged items without removing them. The agent acknowledges only after the tool result is available in its conversation, by passing those IDs on its next `read_guidance` call. If a connection dies before that, the queue returns the same message ID on the next read. A result is a separate message and does not erase the original request.
- Dashboard WebSockets mirror changes to every open browser. They are for visibility and do not deliver work to an agent.

### Delivery adapters and fallback

The dispatcher tries transports in priority order and records each attempt separately from the inbox item:

1. **Live MCP notification.** Send a small event containing the message ID and project/session IDs to a peer registered to the exact chat; message text stays in the inbox. This is a hint only; MCP transport acceptance does not prove the host started a turn or read the message.
2. **Declared host wake.** If the chat has explicitly registered a supported command for that exact conversation, invoke it with structured arguments. Retry with bounded exponential backoff until the agent acknowledges the message or the adapter is disabled. Process launch/exit is not an acknowledgement. The server never guesses a wake command from the host type or chat ID.
3. **Host-initiated pull.** On every user prompt, tool request, reconnect, and configured low-frequency safety poll, the host calls `read_guidance`, receives queued items, then includes their IDs in `acknowledged_message_ids` on its next `read_guidance` call. This is the universal durable fallback, but it cannot wake a host that is idle and does not poll.

Adapters are independent of `send_guidance`: adding a new transport must not change message validation, queue persistence, IDs, or acknowledgement semantics. A delivery attempt can be pending, accepted by a transport, failed, or superseded by the `read_guidance` acknowledgement. The dashboard should report these states honestly and must not label transport acceptance as a delivered/read result.

### Reconnect and multiple clients

Every browser for the same chat session sees the shared Guidance transcript. Agent clients reconnect to the same configured endpoint with exponential backoff, initialize a fresh MCP session, re-register with the same stable chat ID and repository root, and immediately read the inbox. The server retains unhandled Guidance across disconnects and restarts. A newly connected transport may receive another delivery hint; the stable message ID prevents duplicate queue entries.

The dashboard and browser WebSockets use the configured web listener (normally `0.0.0.0:16820`). Regular and experimental MCP each use a separate OS-assigned port bound only to `127.0.0.1`; the dashboard listener does not expose MCP routes. MCP editions keep isolated registries, inboxes, socket identity, and adapter state. Both editions accept any number of registered chat sessions; each connection is scoped to its own project and session. The private MCP ports are printed at process startup and are OS-assigned by default, with optional fixed ports for clients that need stable endpoints across restarts.

## State ownership

- Project architecture and other curated Markdown documents live in the project repository.
- Screenshot evidence stays in its repository. The service may cache disposable render products, never a second authoritative screenshot copy.
- Per-chat inboxes, registries, retry metadata, and transient service state live under the configured Project Companion data directory.
- Cross-session user request tracking lives in `~/.codex/project_todo/project-companion/todo.md`.
