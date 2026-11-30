---
name: remote-app-mirror
description: Mirror the complete, live-sized window of a running app through a browser, with phone swipe and TV remote scrolling. Use when someone wants to view and control an app remotely.
---

# Remote app mirror

Mirror one running app window to a browser. The bundled bridge captures the selected window and forwards supported browser input to it. It does not start or modify the app.

## Workflow

1. Identify the running app window the user wants to mirror. Use the bundled window list when needed; if the match is ambiguous, ask which window to use.
2. Run the skill launcher at `scripts/mirror.py`. It invokes the shared program in `programs/remote-app-mirror/`. The bridge refreshes the selected window's bounds while running, so app resizing and relaunching remain visible. Do not launch another copy of the app.
3. Give the user the URL printed by the bridge. The complete window is fitted to the browser viewport. Browser taps, text, and scroll input are forwarded to the app. At fit size, phone swipes and TV remote arrow/Page keys scroll the app. Pinch zooms the captured window and drag pans while zoomed; **Fit app** resets mirror zoom and pan. On TVs, the **TV keyboard** appends nonempty text to the focused field; submitting it empty clears that field.

## Start the bridge

Use the skill launcher from its installed folder; it resolves the shared program in the `ai-skills` checkout:

```sh
python3 "<skill-directory>/scripts/mirror.py" --list-windows
python3 "<skill-directory>/scripts/mirror.py" --window-title "part of the unique window title"
```

The bridge prints the URL for the mirrored app. Use `--port` to choose another port. Read [bridge limitations](references/bridge-limitations.md) when needed.
