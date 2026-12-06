---
name: antigravity-windows-launch
description: Diagnose Windows GUI apps that start invisibly from Google Antigravity and provide a File Explorer launcher when its command runner uses an isolated desktop.
---

# Antigravity Windows GUI launches

Use this skill when a Windows GUI app launched by Google Antigravity runs without a visible window, regardless of the app's framework.

- Compare the same launch from Antigravity and from File Explorer on the signed-in desktop. If both fail, investigate the app's startup error. A successful build or a running process alone does not verify a visible launch.
- Antigravity's `run_command` has been reported to start child processes on isolated `WinSta0\exebox-*` desktops even with the terminal sandbox disabled. Request Review and Turbo are not reliable fixes, and the Antigravity CLI has also been affected. Check the [upstream Windows issue](https://github.com/google-antigravity/antigravity-cli/issues/1575) and retest on the installed version before treating the workaround as necessary.
- While affected, use the app's executable or existing launcher from File Explorer. If the app needs a build-and-run step and the user wants a double-click launch, provide a `.cmd` launcher that sets the working directory, runs the project's verified build and launch commands, and keeps failure output visible. Use a project-relative location when the launcher belongs in the project.
- Start the launcher from File Explorer on the interactive desktop. Report build verification separately from confirmation that a window actually appeared.
