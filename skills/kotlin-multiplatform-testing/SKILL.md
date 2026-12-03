---
name: kotlin-multiplatform-testing
description: Test Kotlin Multiplatform UI behavior, with Compose Hot Reload for fast iteration and platform tools for native behavior.
metadata:
  short-description: Test Kotlin Multiplatform apps
---

# Kotlin Multiplatform testing

Use this skill when building or testing a Kotlin Multiplatform application.

## Prefer Compose Hot Reload for iterative UI work

When the project supports JetBrains Compose Hot Reload, use it for iterative UI testing. It allows inspecting and exercising the UI without taking control of the user's mouse and keyboard. Follow the project's documented run configuration and hot reload workflow.

Do not use remote-app-mirror or computer-use automation to test a Kotlin Multiplatform project. Use the project's Hot Reload workflow for UI iteration, and command-line platform tools such as ADB or simulator tooling when a native platform behavior must be verified.

## Separate shared UI checks from platform behavior

- Use Hot Reload to review shared Compose layout and interaction behavior.
- Use Android emulator/device tools for Android lifecycle, orientation, input method, system UI, and other Android-specific behavior. For emulator procedures, load the `android-testing` skill.
- Use iOS simulator/device tools for iOS-specific behavior. For simulator procedures, load the `ios-testing` skill.
- State which platform and runtime each check covered. A desktop preview does not prove native Android or iOS behavior.
