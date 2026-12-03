---
name: ios-testing
description: Test iOS apps on connected iPhones and simulators, including device launch, mirror recovery, UI interaction, and network sync acceptance.
metadata:
  short-description: Test iOS apps and device flows
---

# iOS testing

Use the control path that matches the acceptance claim. Use XCTest or Simulator automation for simulator behavior. For a physical iPhone, use `devicectl` to install or launch a test build and the already-authorized iPhone Mirroring/computer-use path for on-device UI interaction when the task permits it.

## Resume a paused iPhone mirror

When the existing iPhone Mirroring window shows a paused or **Resume** state, resume that session before continuing the device test. Use the available computer-use control or the existing-window workflow in the sibling `remote-app-mirror` skill. Do not ask the user to tap Resume when they have already authorized control of the test device. Verify the mirror displays the iPhone screen afterward.

Keep the target clear: interact with the **iPhone Mirroring** window and its Resume control. Do not treat a macOS login prompt as an iPhone prompt or open another app to solve a paused mirror.

## USB launch does not wake the iPhone

`devicectl device process launch` can report that an app launched while the iPhone display remains off and the device remains system-locked. A successful launch is not proof that the target app is foregrounded or advertising on mDNS. Check `devicectl device info lockState` and `devicectl device info displays`; if the phone is locked or its backlight is off, resume the iPhone mirror and verify the app screen before retrying a sync that requires an active listener. Record a discovery timeout in that state as an unmet test precondition, not as evidence of a sync-protocol failure.

## UI input and evidence

- Avoid changing Mac focus while the user is typing. Continue device input only when the active test session allows it.
- After entering text, dismiss the iPhone keyboard with the visible Done/Next action or the permitted device-control method. Verify the value before submitting the form.
- Capture evidence from the current tested build. Record the iOS build, device, flow, outcome, and whether the device was locked or foregrounded. Do not put test credentials in reports.
