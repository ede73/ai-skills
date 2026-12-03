---
name: android-testing
description: Test Android app behavior on emulators, especially orientation changes, Compose UI screenshots, and emulator input setup.
metadata:
  short-description: Test Android apps on emulators
---

# Android testing

Use this skill when building or reviewing Android UI and emulator behavior. Match the test method to the claim: Compose previews are useful for static layout review; emulator tests are required for Android lifecycle, rotation, system UI, input methods, and device interactions.

## Test orientation by rotating the emulator

For a real orientation test, rotate the emulator display and verify the app follows it. Do not change the app manifest to force a test orientation, and do not substitute a `user_rotation` setting or a resized `wm size` for rotating the emulator.

1. Identify the intended device before interacting with it:

   ```sh
   adb devices -l
   adb -s <serial> emu avd name
   ```

2. Rotate the actual emulator. The emulator console command rotates the screen clockwise by 90 degrees:

   ```sh
   adb -s <serial> emu rotate
   ```

   Repeat only as needed to reach the other orientation. The emulator UI's rotate controls are also valid.

3. Verify Android's active display rotation and the captured screen dimensions, then inspect the app screenshot. Useful checks include:

   ```sh
   adb -s <serial> shell dumpsys window displays
   adb -s <serial> shell wm size
   adb -s <serial> exec-out screencap -p > /path/to/evidence.png
   ```

   Check that the emulator frame and app content are both in the expected orientation and that the UI has reflowed. A landscape app drawn sideways inside a portrait emulator frame is a failed test. If the app does not follow rotation, inspect `screenOrientation` and `configChanges` in the merged manifest and fix the app behavior that blocks the expected lifecycle or layout update. Do not add an orientation override to make the screenshot look right.

## Capture Compose layouts without an emulator

For static composable states, prefer the project's Compose Preview or `PreviewLayout` path. Add a focused preview fixture with representative content and the relevant state, then render or capture it using the preview tooling already supported by that project. This is useful for iterating on sizes and visual hierarchy without booting an emulator.

Some Compose Multiplatform projects provide a desktop layout-preview mode. For example, the TablatureAnalyzer chat used:

```sh
./gradlew :composeApp:hotRunDesktopAsync --args=--layout-preview=tab-view
screencapture -x /path/to/evidence/desktop-tab-preview.png
```

Use the project's own preview target and arguments; this example is project-specific. Inspect the resulting image, and label it as a preview capture. A preview can verify static layout, but it does not prove Android rotation, lifecycle, IME, system-bar, or runtime behavior. Use the emulator for those claims and capture evidence from the tested build.

## Inspect screens with UI Automator

When you need screen text, accessibility labels, bounds, or clickable state, first dump the UI Automator hierarchy. It is usually cheaper and faster to inspect than interpreting a screenshot and can provide exact bounds for a target:

```sh
adb -s <serial> shell uiautomator dump /sdcard/window.xml
adb -s <serial> exec-out cat /sdcard/window.xml
```

Read the relevant `text`, `content-desc`, `bounds`, and state attributes. Use a screenshot when the question is about visual appearance, spacing, clipping, color, or hierarchy, or when the XML is missing or incomplete (for example, some Compose canvases expose little accessibility structure). UI Automator output complements visual inspection; it does not replace it for layout quality.

## Dismiss the keyboard after text entry

After typing into a field, close the soft keyboard before continuing to controls below or around the field. A visible keyboard can cover those controls and make the next tap miss its target.

```sh
adb -s <serial> shell input keyevent KEYCODE_BACK
```

Confirm the keyboard is gone and the app screen remains active before continuing. If the field provides a Done, Next, or Search IME action, use the appropriate action when that is part of the intended flow. Keep the keyboard open only while the test is checking keyboard behavior or entering more text.

## Suppress Gboard's stylus handwriting prompt on a test AVD

The repeated handwriting prompt came from Gboard's **Use stylus to write in text fields** feature. Disable it in the emulator's Gboard settings; this is an AVD preference, not an app or manifest change.

Open the Gboard stylus settings screen on the intended emulator:

```sh
adb -s <serial> shell am start -n \
  com.google.android.inputmethod.latin/com.google.android.apps.inputmethod.latin.stylus.StylusSettingsActivity
```

Turn off **Use stylus to write in text fields**. Locate the switch from the current screen using the emulator UI or a fresh UI Automator hierarchy dump; do not reuse hard-coded tap coordinates from a different emulator resolution. Reopen the settings screen to verify it is off, then restart the AVD and verify the setting remains off. This was confirmed to persist across an AVD restart in the source workflow. If the activity name differs in the installed Gboard version, navigate to the same option through Gboard settings rather than changing app code.

## Evidence

- Capture screenshots from the build and device or preview being reviewed. Check image dimensions and visually inspect each capture before using it as evidence.
- Keep runtime and preview evidence distinct. A Compose preview is not proof of runtime orientation behavior.
- When checking both portrait and landscape, test both directions so the app is shown following the emulator each way.
