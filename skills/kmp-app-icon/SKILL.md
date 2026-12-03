---
name: kmp-app-icon
description: Configure app icons and app names for Kotlin Multiplatform / Compose Multiplatform apps — especially when launched directly from a repository via Gradle or Compose Hot Reload, plus packaged desktop bundles and Android adaptive icons.
metadata:
  short-description: Configure KMP Desktop & Android app icons
---

# Kotlin Multiplatform app icons

Use this skill when adding or fixing the app icon and dock/taskbar identity for a Kotlin Multiplatform (Compose Multiplatform) application — especially when launching directly from a repository (`./gradlew run`, `JavaExec`, or Compose Hot Reload) without building a packaged `.app`/`.dmg` first.

## Why direct repo launches show the Java coffee-cup icon

When a Compose Multiplatform desktop app is launched directly from Gradle instead of a packaged native bundle:

- macOS has no `.app/Contents/Info.plist` or `.icns` bundle, so it defaults the Dock icon to the generic Java coffee cup and the menu bar name to `MainKt`.
- Compose Hot Reload re-enters composition without re-running `main()`, so startup-only icon calls can be missed on reload.
- `Window(icon = ...)` sets the window/taskbar icon on Windows and Linux, but does **not** set the macOS Dock icon on its own.

Wire all three layers below so direct repo launches, Hot Reload sessions, and packaged builds all show the real app icon.

## 1. Desktop direct launch (`./gradlew run` and Compose Hot Reload)

Keep a single master RGBA PNG (e.g., `256×256` or `1024×1024`) in `src/desktopMain/resources/app-icon.png`.

### Layer 1: JVM startup flags in `build.gradle.kts` (macOS Dock, zero flash)

Configure `JavaExec` tasks so macOS sets the Dock icon and menu bar name *before* AWT initializes:

```kotlin
val desktopIconFile = projectDir.resolve("src/desktopMain/resources/app-icon.png").canonicalPath
val isMacOs = System.getProperty("os.name").startsWith("Mac", ignoreCase = true)

tasks.withType<JavaExec>().configureEach {
    if (isMacOs) {
        jvmArgs(
            "-Xdock:name=MyApp",
            "-Xdock:icon=$desktopIconFile",
        )
    }
}
```

- Always use `.canonicalPath` so relative paths do not break when Gradle runs from a subproject or different working directory.
- Guard with `isMacOs`; non-macOS JVMs reject `-Xdock:*` flags.

### Layer 2 & 3: Runtime `Taskbar` icon + Compose `Window(icon = ...)` in `Main.kt`

Set `apple.awt.application.name` before AWT/Compose boots, install the runtime `java.awt.Taskbar` icon (both at startup and inside a `SideEffect` for Compose Hot Reload), and pass a `BitmapPainter` to `Window(icon = ...)`:

```kotlin
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.graphics.toComposeImageBitmap
import androidx.compose.ui.window.Window
import androidx.compose.ui.window.application
import java.awt.Taskbar
import java.awt.image.BufferedImage
import javax.imageio.ImageIO

internal val appIconImage: BufferedImage? by lazy {
    object {}.javaClass.getResourceAsStream("/app-icon.png")?.use(ImageIO::read)
}

private val appWindowIcon by lazy {
    appIconImage?.let { BitmapPainter(it.toComposeImageBitmap()) }
}

private var dockIconInstalled = false

private fun installDesktopDockIcon() {
    if (dockIconInstalled) return
    val image = appIconImage ?: return
    dockIconInstalled = true
    runCatching {
        if (Taskbar.isTaskbarSupported()) {
            val taskbar = Taskbar.getTaskbar()
            if (taskbar.isSupported(Taskbar.Feature.ICON_IMAGE)) {
                taskbar.setIconImage(image)
            }
        }
    }
}

fun main() {
    System.setProperty("apple.awt.application.name", "MyApp")
    installDesktopDockIcon()
    application {
        Window(
            onCloseRequest = ::exitApplication,
            title = "MyApp",
            icon = appWindowIcon,
        ) {
            // Ensures Compose Hot Reload also applies/updates the Dock icon live.
            SideEffect { installDesktopDockIcon() }
            MyApp()
        }
    }
}
```

- If the icon is rendered programmatically (e.g., Java2D `BufferedImage(256, 256, BufferedImage.TYPE_INT_ARGB)`), export the same artwork to `src/desktopMain/resources/app-icon.png` so `-Xdock:icon` and runtime `Taskbar` stay identical.
- Wrap `Taskbar` calls in `runCatching` and keep `systemProperty("java.awt.headless", "true")` on `tasks.withType<Test>()` so headless tests and CI never fail when AWT has no display.

## 2. Packaged native desktop bundles (`.dmg`, `.msi`, `.deb`)

For packaged installers via `compose.desktop.application.nativeDistributions`, also declare platform-specific icon files:

```kotlin
compose.desktop {
    application {
        mainClass = "com.example.MainKt"
        nativeDistributions {
            targetFormats(TargetFormat.Dmg, TargetFormat.Msi, TargetFormat.Deb)
            packageName = "MyApp"
            macOS {
                bundleID = "com.example.myapp"
                iconFile.set(project.file("src/desktopMain/resources/app-icon.icns"))
            }
            windows {
                iconFile.set(project.file("src/desktopMain/resources/app-icon.ico"))
            }
            linux {
                iconFile.set(project.file("src/desktopMain/resources/app-icon.png"))
            }
        }
    }
}
```

On macOS, generate `app-icon.icns` from a `1024×1024` master PNG using `sips` + `iconutil -c icns` (with an `.iconset` directory containing `16`, `32`, `128`, `256`, `512` and `@2x` variants).

## 3. Android launcher icon (in the same KMP repo)

For the `androidApp` module:

1. Provide adaptive icon layers in `androidApp/src/main/res/`:
   - `drawable/ic_launcher_background.xml` (solid color or vector background)
   - `drawable/ic_launcher_foreground.xml` (vector artwork sized on a `108dp × 108dp` canvas with key content inside the center `72dp` safe zone)
   - `mipmap-anydpi-v26/ic_launcher.xml` and `mipmap-anydpi-v26/ic_launcher_round.xml` pointing to both drawables
2. Provide raster fallback PNGs in `mipmap-xxxhdpi/ic_launcher.png` and `ic_launcher_round.png` for pre-API 26 devices and tooling.
3. Reference both in `androidApp/src/main/AndroidManifest.xml`:
   ```xml
   <application
       android:icon="@mipmap/ic_launcher"
       android:roundIcon="@mipmap/ic_launcher_round"
       android:label="MyApp">
   ```

## Verification checklist

- **Direct desktop launch**: Run the repo's Gradle launch or Hot Reload task and confirm the macOS Dock (or Windows/Linux taskbar) shows the custom icon and app name immediately — no Java coffee cup and no `MainKt`.
- **Headless tests**: Run desktop unit tests (`./gradlew :shared:desktopTest`) to confirm `Taskbar` / icon code never throws in headless mode.
- **Packaged app (when applicable)**: Build the `.dmg`/`.msi`/`.deb` and check the bundle icon in Finder/Explorer.
- **Android (when applicable)**: Install the debug APK on an emulator or device and check the launcher icon in the app drawer (both circular and squircle/rounded-square masks).
