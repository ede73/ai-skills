# MCP registration and scope

The regular and experimental MCP endpoints accept any chat that can reach their loopback listener. There is no persistent chat allowlist and no per-edition chat-count limit. Registration requires a nonempty stable `chat_id` (or compatible `session_key`/`thread_id`) and an existing repository directory.

After registration, that MCP connection is scoped to its registered project and session. Tool calls for another project/session are rejected. A reconnect reuses the same chat ID and repository root, then reads the durable Guidance inbox.

MCP listeners bind to loopback by default. The dashboard can be exposed on a private LAN for the owner's browser clients. The service has no login or bearer-token requirement; do not expose it through public port forwarding. Browser and MCP request payloads are not written to the diagnostic event log.

Codex host configuration must keep Project Companion optional. Do not set `mcp_servers.<id>.required = true`: an unavailable required server makes Codex startup or resume fail. Prefer leaving the field unset or setting it to `false`, and keep local chat IDs and endpoints out of shared configuration.
