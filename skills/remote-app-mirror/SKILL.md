---
name: remote-app-mirror
description: Mirror the complete, live-sized window of a running app through a browser, with phone swipe and TV remote scrolling. Use when someone wants to view and control an app remotely.
metadata:
  short-description: Mirror and control a running app in a browser
---

# Remote app mirror

Mirror one running app window to a browser. The bundled bridge captures the selected window and forwards supported browser input to it. It does not start or modify the app.

## Workflow

1. Identify the running app window the user wants to mirror. Use the bundled window list when needed; if the match is ambiguous, ask which window to use.
2. Run the shared implementation at `programs/remote-app-mirror/mirror.py` in the `ai-skills` repository. Resolve the symlink of this skill's directory first (`pwd -P` or `realpath`) before going two levels up to the repository root (`<repo>/skills/remote-app-mirror`); do not use a skill-local launcher. The program refreshes the selected window's bounds while running, so resizing or relaunching the app remains visible. Do not launch another copy of the app.
3. Give the user the URL printed by the bridge. The complete window is fitted to the browser viewport. Browser taps, text, and scroll input are forwarded to the app. At fit size, phone swipes and TV remote arrow/Page keys scroll the app; visible Top/Up/Down controls provide the same actions, and Top scrolls in bounded steps. Pinch zooms the captured window and drag pans while zoomed; **Fit full window** resets mirror zoom and returns the app to the top. Touching the mirrored image does not focus the hidden text-capture field, so it will not summon the phone keyboard on unrelated taps. Use **TV keyboard** to open its visible input when typing; submitting nonempty text appends it to the focused app field, while submitting empty text clears that field. Since the app is mirrored as an image, the bridge cannot tell which app control is a text box and cannot automatically open a keyboard only for those controls.

## Start the bridge

Run the shared program directly. Substitute this skill's absolute directory for `<skill-directory>`:

```sh
repo_root="$(cd "<skill-directory>/../.." && pwd -P)"
python3 "$repo_root/programs/remote-app-mirror/mirror.py" --list-windows
python3 "$repo_root/programs/remote-app-mirror/mirror.py" --window-title "part of the unique window title"
```

The bridge prints the URL for the mirrored app. Use `--port` to choose another port. Read [bridge limitations](references/bridge-limitations.md) when needed.
