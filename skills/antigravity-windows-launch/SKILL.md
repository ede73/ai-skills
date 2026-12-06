---
name: antigravity-windows-launch
description: Diagnose Windows GUI apps that start invisibly from Google Antigravity and use a File Explorer launcher or desktop-hosted MCP bridge when its command runner uses an isolated desktop.
---

# Antigravity Windows GUI launches

Use this skill when a Windows GUI app launched by Google Antigravity runs without a visible window, regardless of the app's framework.

- Compare the same launch from Antigravity and from File Explorer on the signed-in desktop. If both fail, investigate the app's startup error. A successful build or a running process alone does not verify a visible launch.
- Antigravity's `run_command` has been reported to start child processes on isolated `WinSta0\exebox-*` desktops even with the terminal sandbox disabled. Request Review and Turbo are not reliable fixes, and the Antigravity CLI has also been affected. Check the [upstream Windows issue](https://github.com/google-antigravity/antigravity-cli/issues/1575) and retest on the installed version before treating the workaround as necessary.
- While affected, use the app's executable or existing launcher from File Explorer. If the app needs a build-and-run step and the user wants a double-click launch, provide a `.cmd` launcher that sets the working directory, runs the project's verified build and launch commands, and keeps failure output visible. Use a project-relative location when the launcher belongs in the project.
- Start the launcher from File Explorer on the interactive desktop. Report build verification separately from confirmation that a window actually appeared.

## Let Antigravity trigger a visible launch

When the user wants Antigravity to start an app without a manual click each time, use a desktop-hosted MCP bridge.

1. Start the MCP server independently from File Explorer on the signed-in Windows desktop. A Python server using the MCP SDK's Streamable HTTP transport is one option. Keep approval prompts for commands in Antigravity as configured.
2. Bind the server to loopback and require a per-install bearer token. Expose named actions such as `launch_bookkeeping` that invoke known local launchers with fixed arguments and working directories. Keep the server under the signed-in user's normal account and leave arbitrary command strings out of the tool interface.
3. Add the server's loopback `serverUrl` and authorization header to Antigravity's MCP configuration. Find the active file under **Customizations → Installed → MCP Servers → Copy Config File Path** and preserve existing entries. Ask Antigravity to call the named MCP tool so the desktop-hosted process performs the launch. [Google's Antigravity MCP configuration](https://antigravity.google/docs/mcp/)
4. Verify that Antigravity lists the tool, a call reaches the server, and a window actually appears on the interactive desktop. Start with an app that needs no personal data. Report these checks separately and keep the Explorer launcher as a fallback.

Retest ordinary launches after an Antigravity update and retire the bridge once the native runner reliably opens windows on the interactive desktop.
