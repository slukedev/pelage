# App setup: NativeApp.toml

One file describes the app: its name, id, version, icon, URL schemes and app links, document
types, permission strings and background work. `crates/pelage-app` validates it and writes every platform's icons and
packaging files from it: an `.icns` and `Info.plist` for macOS, an asset catalog and `Info.plist`
for iOS, `.ico`, application manifest, resource script, compiled `.res` and MSIX manifest for
Windows, a desktop entry, AppStream metainfo and hicolor icons for Linux, and launcher icons,
`strings.xml`, a manifest fragment and Gradle properties for Android.

The crate has no GPUI dependency and builds in seconds, so it works as a build dependency and as
a command-line tool.

## Minimal example

```toml
[app]
name = "Notes"
id = "com.example.notes"
description = "Quick notes."

[icon]
source = "icon.png"
```

`version` and the executable name come from the `Cargo.toml` next to the manifest (or from
Cargo, in a build script). A crate with `version.workspace = true` takes the workspace's
`[workspace.package] version`, from its `package.workspace` path or the nearest directory above
with a `[workspace]`; `--version 1.4.2` on the command line sets it outright. `description` is optional, but AppStream needs a summary, so it falls
back to the name without it. `long_description` is the full text for AppStream's `<description>`
and store listings: paragraphs separated by blank lines, lines inside one joined with a space,
at most 4000 bytes. Without it, AppStream's description is the one line.

## Full example

```toml
[app]
name = "Field Notes"                # Shown to people. One line, at most 255 bytes.
id = "com.example.field-notes"      # Reverse DNS. Bundle id, desktop file id, MSIX identity.
version = "1.4.2"                   # Default: the crate's version. 1 to 3 numbers, optional -pre.
build = 42                          # CFBundleVersion and versionCode. 1 to 2100000000. Default 1.
publisher = "Example Ltd"           # CompanyName, MSIX publisher, AppStream developer.
description = "Notes that sync across your devices."  # One line.
long_description = """
Field Notes keeps your notes on every device you use.

Search finds any note in an instant.
"""                                 # Paragraphs split at blank lines. AppStream <description>.
category = "productivity"           # See the category table.
copyright = "Copyright 2026 Example Ltd"
accent = "#1E6FD9"                  # iOS AccentColor, AppStream branding colour.
executable = "field-notes"          # Default: the crate's name. No ".exe".
license = "MIT"                     # SPDX expression, AppStream project_license.
homepage = "https://example.com/notes"   # https only. AppStream homepage.
release_date = "2026-12-01"         # YYYY-MM-DD. AppStream release of this version.

[icon]
source = "icon.png"                 # Required. Square PNG, 1024x1024 or larger.
dark = "icon-dark.png"              # iOS dark appearance.
tinted = "icon-tinted.png"          # iOS tinted appearance, Android themed icon and notification icon.
background = "#F4F1EA"              # Android adaptive background, MSIX tile, iOS flattening.
android_inset = 21                  # dp of margin on each side of the 108 dp adaptive canvas.
linux_svg = "icon.svg"              # Scalable icon for Linux, copied as is after checks.
symbols = ["icons/school-symbolic.svg"]  # The app's own symbolic icons, installed into hicolor.

[urls]
schemes = ["fieldnotes"]            # fieldnotes:// opens the app.
links = ["https://notes.example.com/open/"]  # Universal links and App Links under this prefix.

[background]
refresh = true                      # pelage::system's background refresh, declared for iOS.

[[documents]]
name = "Field Notes Document"
extensions = ["fnote"]              # Lowercase, no dot.
mime = "application/vnd.example.fieldnotes"
role = "editor"                     # "viewer" (default) or "editor".

[[documents]]
name = "Plain Text"
extensions = ["txt", "text"]
mime = "text/plain"
uti = "public.plain-text"           # Someone else's type: declare it is opened, do not export it.

[permissions]                       # Each is the sentence the OS shows when it asks.
camera = "Attach photos to a note."
microphone = "Record voice notes."
location = "Tag a note with where you wrote it."
notifications = "Remind you about a note."

[platforms.macos]
minimum = "26.0"                    # LSMinimumSystemVersion. Default 26.0.

[platforms.ios]
minimum = "26.0"                    # MinimumOSVersion. Default 26.0.

[platforms.android]
min_sdk = 31                        # Default and lowest: 31, the pelage library's.
application_id = "com.example.fieldnotes"  # Optional override; see the id rules.

[platforms.windows]
msix_publisher = "CN=Example Ltd, O=Example Ltd, C=GB"  # Your signing certificate's subject.

[platforms.linux]                   # Nothing to set yet.
```

Unknown keys and tables are errors that name the key and its line, so a typo never passes
silently:

```text
error: NativeApp.toml is not a valid NativeApp.toml:
TOML parse error at line 14, column 1
   |
14 | colour = "red"
   | ^^^^^^
unknown field `colour`, expected one of `name`, `id`, `version`, ...
```

## Rules

| Field | Rule |
|---|---|
| Text (`name`, `publisher`, `description`, `copyright`, document names, permission strings) | One line, no leading or trailing space, at most 512 bytes. No control characters, no bidirectional overrides or isolates (U+202A to U+202E, U+2066 to U+2069, U+061C), which can make a name read differently from what it is. Quotes, `<`, `&`, emoji and every other character are fine and escaped per format |
| `long_description` | Paragraphs at blank lines, each under the one-line rules above, at most 4000 bytes in all |
| `id` | The runtime's rule: ASCII letters, digits, `-` and `.`, at least two non-empty segments, at most 155 bytes |
| Android `applicationId` | Each segment starts with a letter; letters, digits and `_`. The generator replaces `-` with `_` (`com.example.field-notes` becomes `com.example.field_notes`). A segment starting with a digit cannot be fixed that way: set `[platforms.android] application_id` |
| MSIX identity | The id, 3 to 50 bytes. The publisher is `msix_publisher`, else `CN=<publisher>` when the publisher has no characters a distinguished name must escape |
| `version` | 1 to 3 numbers, each at most 65535 (Windows), no leading zeros, optional `-pre` or `+build`. Apple and Windows get the numbers (`1.4.2`, `1.4.2.0`); Android `versionName` and AppStream get the text as written |
| `build` | 1 to 2100000000 (Play's `versionCode` limit) |
| Colours | `#RRGGBB` |
| `[urls] schemes` | RFC 3986 (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`), lowercase, 2 to 39 characters (the MSIX limit), unique. Refused: `http`, `https`, `file`, `javascript`, `data`, `blob`, `about`, `content`, `intent`, `android-app`, `mailto`, `tel`, `sms`, `ftp`, `ws`, `wss`, `jar`, `resource`, `chrome`, `filesystem`, `vbscript`, `view-source` and every `ms-` scheme |
| `[urls] links` | At most 16, unique. `https://`, a lowercase host name with a dot (no port or user), and a path prefix that ends with `/` of letters, digits, `-`, `_`, `.` and `~` (no query or fragment). `https://example.com` claims the whole host |
| `[background] refresh` | `true` or `false` (default) |
| Document `mime` | `type/subtype` per RFC 6838, lowercase, type one of `application`, `audio`, `font`, `image`, `model`, `text`, `video` |
| Document `extensions` | At least one; 1 to 32 lowercase letters, digits, `-`, `_`; no dot; not shared with another document type |
| Document `uti` | A Uniform Type Identifier. Without it the app declares (exports) `<id>.<slug of name>` and owns it |
| Icon paths | Relative to the manifest's directory, and inside it after resolving symlinks. Absolute paths and `..` that leave the directory are refused |
| Icon PNGs | PNG, square, 1024 to 4096 pixels, file at most 64 MiB. Both limits are checked from the file size and the header before any pixel is decoded. Palette, grayscale, 16-bit and alpha PNGs are converted to 8-bit RGBA |
| `linux_svg` | `.svg`, at most 4 MiB, UTF-8, an `<svg>` root. No DOCTYPE or entity declarations, no processing instructions but the XML declaration, no scripts, `foreignObject` or event handler attributes. Links (`href`, `xlink:href`, `src`) and `url()` may only point at `#fragments` in the file; `@import` and backslashes are refused. A filter for your own icon, not a sanitizer for untrusted files |
| `symbols` | Each `<name>-symbolic.svg`, named with ASCII letters, digits, `-`, `_` and `.`, listed once, with the same checks as `linux_svg`. Linux packages install them as `icons/hicolor/symbolic/apps/<name>-symbolic.svg`, so the icon theme finds `<name>`; register the same files with `pelage::icons::register` to draw them when the app runs uninstalled |
| `android_inset` | 0 to 36 dp. The default, 21, keeps the art in the 66 dp safe zone |

## Categories

| `category` | macOS `LSApplicationCategoryType` | Desktop `Categories` | Android `appCategory` |
|---|---|---|---|
| `business` | `public.app-category.business` | `Office` | `productivity` |
| `developer-tools` | `public.app-category.developer-tools` | `Development` | |
| `education` | `public.app-category.education` | `Education` | |
| `finance` | `public.app-category.finance` | `Office;Finance` | `productivity` |
| `games` | `public.app-category.games` | `Game` | `game` |
| `graphics-design` | `public.app-category.graphics-design` | `Graphics` | |
| `medical` | `public.app-category.medical` | `Science;MedicalSoftware` | |
| `music` | `public.app-category.music` | `AudioVideo;Audio` | `audio` |
| `navigation` | `public.app-category.navigation` | `Utility;Maps` | `maps` |
| `news` | `public.app-category.news` | `Network;News` | `news` |
| `photography` | `public.app-category.photography` | `Graphics;Photography` | `image` |
| `productivity` | `public.app-category.productivity` | `Office` | `productivity` |
| `social-networking` | `public.app-category.social-networking` | `Network;Chat` | `social` |
| `utilities` | `public.app-category.utilities` | `Utility` | |
| `video` | `public.app-category.video` | `AudioVideo;Video` | `video` |

Without a category the desktop entry says `Utility` and the others say nothing.

## Permissions

| Key | Apple usage description | Android permission | MSIX capability |
|---|---|---|---|
| `camera` | `NSCameraUsageDescription` | `CAMERA` | `webcam` |
| `microphone` | `NSMicrophoneUsageDescription` | `RECORD_AUDIO` | `microphone` |
| `photos` | `NSPhotoLibraryUsageDescription` (iOS also `NSPhotoLibraryAddUsageDescription`) | none: the photo picker needs no permission | `picturesLibrary` |
| `location` | `NSLocationWhenInUseUsageDescription` | `ACCESS_COARSE_LOCATION`, `ACCESS_FINE_LOCATION` | `location` |
| `contacts` | `NSContactsUsageDescription` | `READ_CONTACTS` | `contacts` |
| `calendars` | `NSCalendarsFullAccessUsageDescription` | `READ_CALENDAR`, `WRITE_CALENDAR` | `appointments` |
| `bluetooth` | `NSBluetoothAlwaysUsageDescription` | `BLUETOOTH_CONNECT`, `BLUETOOTH_SCAN` | `bluetooth` |
| `local_network` | `NSLocalNetworkUsageDescription` | `INTERNET` | `privateNetworkClientServer` |
| `notifications` | none: Apple asks without a string | none: the pelage library declares `POST_NOTIFICATIONS` | |

Android and Windows do not show the sentence; it is still required, so every platform's manifest
says why. Linux has no permission manifest: portals ask at the time of use.

An Android app gets `POST_NOTIFICATIONS` from the pelage library's manifest whether or not
it sets `notifications`. One that never notifies removes it in its own manifest:

```xml
<uses-permission android:name="android.permission.POST_NOTIFICATIONS" tools:node="remove" />
```

## Generating

```sh
cargo run -p pelage-app -- check                       # validate the manifest and icons
cargo run -p pelage-app -- generate                    # every platform into target/native-app
cargo run -p pelage-app -- generate --manifest app/NativeApp.toml --out dist/app \
    --platform ios --platform android
cargo run -p pelage-app -- generate --version 1.4.2    # when [app] version is missing
```

Errors name the field and say what to change, without a backtrace, and the exit status is 1
(2 for a bad command line). Output is deterministic: no timestamps, sorted keys, the same bytes
on every run. Every file is written to a temporary file in its directory and renamed into
place. Every output path is built from fixed names and the validated id and checked to stay
inside the output directory, and a directory inside it that is a symlink to elsewhere is refused.

```text
target/native-app/
├── macos/
│   ├── AppIcon.icns                   16, 32, 64, 128, 256, 512, 1024 (16@2x to 512@2x), PNG entries
│   ├── App.entitlements               with [urls] links: associated domains
│   └── Info.plist
├── ios/
│   ├── Assets.xcassets/
│   │   ├── Contents.json
│   │   ├── AccentColor.colorset/Contents.json             with [app] accent
│   │   └── AppIcon.appiconset/
│   │       ├── Contents.json          one 1024 universal icon, dark and tinted appearances
│   │       ├── AppIcon.png            opaque (flattened onto [icon] background, else white)
│   │       ├── AppIcon-Dark.png       with [icon] dark
│   │       └── AppIcon-Tinted.png     with [icon] tinted
│   ├── bundle/
│   │   ├── AppIcon60x60@2x.png        120, for bundling without actool
│   │   └── AppIcon60x60@3x.png        180
│   ├── AppIcon-1024.png               the App Store icon
│   ├── App.entitlements               with [urls] links: associated domains
│   └── Info.plist
├── windows/
│   ├── app.ico                        16, 20, 24, 32, 40, 48, 64, 256, PNG entries
│   ├── app.manifest
│   ├── app.rc                         resource script: icon, manifest, version
│   ├── app.res                        the same, compiled
│   ├── app-no-manifest.res            icon and version only
│   └── msix/
│       ├── AppxManifest.xml
│       └── Assets/                    Square44x44Logo (scale-100/200, targetsize-16..256 plated
│                                      and unplated), Square150x150Logo, Wide310x150Logo,
│                                      StoreLogo, SplashScreen, at scale-100 and scale-200
├── linux/
│   ├── <id>.desktop
│   ├── <id>.metainfo.xml
│   ├── mime/packages/<id>.xml         with document types the app owns
│   └── icons/hicolor/{16,24,32,48,64,128,256,512}x…/apps/<id>.png, scalable/apps/<id>.svg, symbolic/apps/<name>-symbolic.svg
└── android/
    ├── AndroidManifest.xml            fragment for the manifest merger
    ├── app.properties                 applicationId, versionCode, versionName, minSdk, label
    └── res/
        ├── mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher.png, ic_launcher_round.png
        ├── mipmap-anydpi-v26/ic_launcher.xml, ic_launcher_round.xml
        ├── drawable/ic_stat_notify.png                        24 px, the notification icon
        ├── drawable-{mdpi..xxxhdpi}/ic_launcher_foreground.png, ic_launcher_monochrome.png
        ├── drawable-{hdpi..xxxhdpi}/ic_stat_notify.png        36 to 96 px
        └── values/ic_launcher_background.xml, strings.xml
```

Icons are resized with Lanczos-3 on premultiplied alpha, after halving with a box filter while
the image is at least twice the target, so transparent edges keep their colour instead of
darkening and an opaque solid colour stays exactly that colour.

## From build.rs

```toml
# Cargo.toml
[build-dependencies]
pelage-app = { git = "https://github.com/slukedev/pelage" }
```

```rust
// build.rs
fn main() {
    pelage_app::build::configure();
}
```

`configure` reads `NativeApp.toml` next to `Cargo.toml` and:

- fails the build with the error message when the manifest or an icon is invalid;
- prints `cargo:rerun-if-changed` for the manifest and every icon file;
- sets `PELAGE_APP_ID`, `PELAGE_APP_NAME`, `PELAGE_APP_BUILD` and
  `PELAGE_APP_VERSION` for the crate, which `pelage::app_info!()` reads;
- generates the target platform's files into `$OUT_DIR/native-app/<platform>/` (no files for a
  target the generator does not know; the icons are still checked);
- on Windows with the MSVC linker, links `app-no-manifest.res` into the crate's binaries with
  `cargo:rustc-link-arg-bins`, so the executable gets the icon and version information without
  rc.exe.

`pelage_app::build::Config` changes the defaults: `.manifest(path)`,
`.link_resources(false)`, and `.embed_manifest(true)` to link `app.res`, which carries the
generated application manifest. That last one is off because GPUI's `windows-manifest` feature,
on in Pelage's GPUI dependency, embeds a manifest of its own (as id 1, US English), and two
manifest resources with the same id fail the link. GPUI's manifest has the same DPI awareness,
Windows 10 compatibility and Common Controls 6, but not `longPathAware` or the UTF-8 code page.

Icon resizing runs in the build script, which Cargo builds without optimization by default; a
build that regenerates (when the manifest or an icon changes) takes a few seconds. To speed it up:

```toml
[profile.dev.build-override]
opt-level = 2
```

## Using the files

### macOS

Copy `macos/Info.plist` to `<App>.app/Contents/Info.plist`, `macos/AppIcon.icns` to
`Contents/Resources/AppIcon.icns`, and the executable (named `[app] executable`) to
`Contents/MacOS/`. The plist sets `CFBundleIconFile`, so no asset catalog is needed.

With `[urls] links`, sign with `macos/App.entitlements` (`codesign --entitlements`), merged into
the app's own entitlements if it has others. It holds `com.apple.developer.associated-domains`
with `applinks:<host>` for each host, which needs a provisioning profile that allows Associated
Domains. The same goes for `ios/App.entitlements`.

### iOS

With Xcode, add `ios/Assets.xcassets` to the target and use `ios/Info.plist`. Without Xcode, as
`scripts/ios/bundle.sh` does (it runs no `actool`), copy `ios/Info.plist` into the `.app`, then
replace the platform keys for the simulator and copy the bundle icons:

```sh
cp target/native-app/ios/Info.plist "$app/Info.plist"
plutil -replace CFBundleExecutable -string "$example" "$app/Info.plist"
plutil -replace CFBundleSupportedPlatforms -json '["iPhoneSimulator"]' "$app/Info.plist"   # simulator only
plutil -replace DTPlatformName -string iphonesimulator "$app/Info.plist"                   # simulator only
cp target/native-app/ios/bundle/*.png "$app/"
```

With `[background] refresh = true`, the plist lists `<id>.refresh` in
`BGTaskSchedulerPermittedIdentifiers` and adds `fetch` to `UIBackgroundModes`, which
`pelage::system::register_background_refresh` needs ([system.md](system.md#background-refresh)).

The plist's `CFBundleIcons` names `AppIcon60x60`, which iOS finds as the two PNGs in the bundle;
`CFBundleIconName` and `NSAccentColorName` take effect only with an asset catalog compiled by
`actool`. The generated plist has every key in the table in [ios.md](ios.md), and
`UIRequiredDeviceCapabilities` `arm64`. Opened documents arrive as copies
(`LSSupportsOpeningDocumentsInPlace` false).

`bundle.sh` does not read the manifest yet; the lines above are what such an option would run.

### Windows

The build helper links the resource. With your own toolchain compile `windows/app.rc` with rc.exe,
llvm-rc or windres instead (drop its manifest line if GPUI embeds one). For MSIX, put the exe in
a folder with `windows/msix/AppxManifest.xml` and `Assets/`, then `makeappx pack` and `signtool
sign` with the certificate whose subject is `msix_publisher`. The package depends on the
`Microsoft.WindowsAppRuntime.2` framework package; set its `MinVersion` to the runtime version
you test with (the generator writes `0.0.0.0`).

The MSIX manifest also declares a startup task (`windows.startupTask`), which
`system::set_launch_at_login` turns on and off when the app runs packaged. It starts off, and
its `TaskId` comes from the id: `com.example.field-notes` gives `ComExampleFieldNotesStartup`.

It declares a toast activator too, as the Windows App SDK asks of a packaged app that posts
notifications: a `windows.toastNotificationActivation` extension and a `windows.comServer` class
that starts the exe with `----AppNotificationActivated:`. Both use one CLSID, a name-based (v5)
UUID of the id in a fixed namespace, so it stays the same across runs and versions. Changing
the id changes it.

### Linux

Install `<id>.desktop` to `share/applications/`, `<id>.metainfo.xml` to `share/metainfo/`,
`icons/` to `share/icons/`, `mime/packages/<id>.xml` to `share/mime/packages/` (then
`update-mime-database`), and the executable on `PATH`: `Exec` names it without a path. Packages
that install elsewhere rewrite `Exec`. `StartupWMClass` is the id, so pass the id as the window's
`app_id` in GPUI's `WindowOptions` to match windows to the entry. `appstreamcli validate` and
`desktop-file-validate` check the two files.

### Android

Add `android/res` as a resource directory and `android/AndroidManifest.xml` as a manifest the
merger applies over the main one, and read `android/app.properties` in Gradle. For the sample:

```kotlin
// android/sample/build.gradle.kts
val ngApp = providers.gradleProperty("ngApp").orNull   // -PngApp=<out>/android
val app = ngApp?.let { dir ->
    java.util.Properties().apply { file("$dir/app.properties").inputStream().use(::load) }
}

android {
    defaultConfig {
        if (app != null) {
            applicationId = app.getProperty("applicationId")
            versionCode = app.getProperty("versionCode").toInt()
            versionName = app.getProperty("versionName")
            minSdk = app.getProperty("minSdk").toInt()
        }
    }
    sourceSets {
        if (ngApp != null) {
            getByName("main") { res.directories.add("$ngApp/res") }
            // Build-type manifests merge over the main one.
            getByName("debug") { manifest.srcFile("$ngApp/AndroidManifest.xml") }
            getByName("release") { manifest.srcFile("$ngApp/AndroidManifest.xml") }
        }
    }
}
```

The fragment sets `android:icon`, `android:roundIcon` and `android:label` (`@string/app_name`)
with `tools:replace`, adds the permissions except `POST_NOTIFICATIONS` (the library declares
it), and adds intent filters to
`PelageActivity`, the launcher activity and the app's only exported component: `VIEW` with
`DEFAULT` and `BROWSABLE` for each URL scheme, the same with `android:autoVerify="true"` for each
app link (`https`, its host, and `pathPrefix` unless it claims the whole host), and `VIEW` with
`DEFAULT` for each document MIME type on `content:` URIs. Nothing else is exported. The app reads the URL or document from its
launch intent.

`ic_stat_notify` replaces the library's notification bell. It is a white mask on
transparency, as Android draws status bar icons from alpha alone: the tinted icon's brightness
times its alpha, else the source's alpha. An opaque source with no tinted icon has no shape to
mask, so nothing is written and the bell stays; set `[icon] tinted` to get one.

`scripts/android/build.sh` and the sample's Gradle file do not read the manifest yet; the snippet
above is the integration, unverified here because no Android SDK was available.

## Not covered

- Signing, notarization, sandboxing and entitlements other than associated domains: each
  platform's own tools.
- The site's half of app links: `/.well-known/apple-app-site-association` (team id and bundle
  id) and `/.well-known/assetlinks.json` (package name and signing certificate SHA-256), which
  name signing details only the developer has.
- Localized names and strings.
- macOS and iOS asset catalogs are not compiled; that needs Xcode's `actool`.
