<div align="center">

<img src=".github/readme-images/app-icon.svg" width="128" height="128" alt="KomaKit logo" />

# KomaKit

**A standalone Android manga reader based on Komikku, built around a modular plugin system.**

<!-- Android, desktop and plugin releases share one release page, so badges and links filter by tag.
     GitHub's tag search needs the major version: change "v0" in the links when a component reaches 1.0. -->
[![Android release](https://img.shields.io/github/v/release/krakerz/KomaKit?filter=v*&style=for-the-badge&logo=android&logoColor=white&label=Android&color=7EC8E3)](https://github.com/krakerz/KomaKit/releases?q=tag%3Av0&expanded=true)
[![Desktop release](https://img.shields.io/github/v/release/krakerz/KomaKit?filter=desktop-v*&style=for-the-badge&logo=gtk&logoColor=white&label=Desktop&color=7EC8E3)](https://github.com/krakerz/KomaKit/releases?q=tag%3Adesktop-v0&expanded=true)
[![Downloads](https://img.shields.io/github/downloads/krakerz/KomaKit/total?style=for-the-badge&logo=android&logoColor=white&label=Downloads&color=4A5A6A)](https://github.com/krakerz/KomaKit/releases)
[![Android](https://img.shields.io/badge/Android-8.0%2B-3DDC84?style=for-the-badge&logo=android&logoColor=white)](https://github.com/krakerz/KomaKit/releases?q=tag%3Av0&expanded=true)
[![License](https://img.shields.io/github/license/krakerz/KomaKit?style=for-the-badge&label=License&color=5C7CFA)](LICENSE)

[Installation](#installation) • [Features](#features) • [Plugins](#modular-plugin-system) • [Building](#building-from-source) • [FAQ](#faq)

</div>

## Description

Most manga readers either hard-wire extra features (live translation, custom overlays, external tools) directly into the app or leave them out completely. **KomaKit** takes [Komikku](https://github.com/komikku-app/komikku) as a standalone base and adds an isolated, capability-based **plugin layer**:

- Plugins can be **bundled** or installed as **separate Android APKs** and communicate over a typed AIDL/JSON contract ([komakit-plugin-api](https://github.com/krakerz/komakit-plugin-api)).
- External plugins require explicit **user trust** (verified by signing certificate SHA-256) before they can run.
- Plugins integrate cleanly into the reader through **page overlays** (text or pre-rendered typeset crops) and **bottom-bar actions**, and manage their own settings inside **Settings → Plugins**.

> [!NOTE]
> KomaKit does **not** ship any manga sources or content.

## Features

### Modular Plugin System
- **Centralized management (`Settings → Plugins`):** Enable or disable plugins, inspect requested permissions and signing certificate SHA-256 before trusting, revoke trust, or uninstall external plugin APKs directly.
- **Reader overlays:** Paged and webtoon overlay support for text boxes, inpainted background patches, server-typeset image crops, tap-to-inspect original/translated text, and a reader toggle to show or hide overlay borders.
- **Reader toolbar actions:** Plugins can add toggleable buttons directly to the reader's bottom bar, refreshing active overlays when toggled.
- **Per-plugin settings & cache control:** Host-rendered settings screens driven by each plugin's schema, plus centralized **Clear cache** (immediate clear for a single active plugin, multi-select checklist when 2+ plugins are active, and per-plugin clear in overflow menus and plugin settings).
- **In-app plugin updates:** Checks GitHub Releases for known trusted external plugins (such as Fukidashi), verifies APK signatures against the installed package, and launches the system installer.

### Reader & Library (Komikku Base)
- **Mihon-compatible extensions:** Full compatibility with standard Mihon extension repositories and local manga folders.
- **Customizable reader:** Paged (LTR, RTL, vertical) and webtoon modes, cropping, colour filters, dual-page split, and per-series reader settings.
- **Library & organization:** Categories, filters, smart sorting, global search, automatic updates, and offline chapter downloads.
- **Tracking & sync:** Built-in Kitsu tracking out of the box; MyAnimeList, AniList, Shikimori, Bangumi, Discord Rich Presence, and Google Drive sync supported when configured with your own app keys (see [App keys](#app-keys)).
- **In-app app updates:** Checks this repository's GitHub Releases for new KomaKit versions.

### Ecosystem & Roadmap

| Component | Repository | Status |
|---|---|---|
| **Plugin API & template** | [krakerz/komakit-plugin-api](https://github.com/krakerz/komakit-plugin-api) | Available |
| **Fukidashi live-translation plugin** | [krakerz/Fukidashi-Server](https://github.com/krakerz/Fukidashi-Server) | Available (OCR + live translation + server-typeset overlays) |
| **KomaKit Desktop** | This repo (`desktop-core/`, `desktop-gtk/`) | Available (Linux and Windows, GTK4/Libadwaita + JVM sidecar) |
| **Novel reading support** | Planned (Phase 2) | Planned |

## Dependencies

### Runtime
- **Android:** Android 8.0 (API 26) or newer
- **Desktop (Linux):** GTK **4.14+** and Libadwaita **1.5+** (Java 25 runtime is bundled)
- **Desktop (Windows):** Self-contained zip (GTK 4, Libadwaita, and Java 25 runtime are bundled)
- **Desktop (macOS Apple Silicon):** Self-contained `.app` bundle (GTK 4, Libadwaita, `gdk-pixbuf`, and Java 25 runtime are bundled)

### Build
- **Android:** JDK **21–25** (JDK 25 recommended), Android SDK with platform **37.2** (`compileSdk`), and the NDK version listed in `gradle/mihon.versions.toml`
- **Desktop:** Rust (2024 edition), GTK **4.14+**, Libadwaita **1.5+**, `pkg-config`, and JDK **25**

## Installation

| Download | Latest version | Notes |
|---|---|---|
| **KomaKit for Android** | [![Android](https://img.shields.io/github/v/release/krakerz/KomaKit?filter=v*&label=Android)](https://github.com/krakerz/KomaKit/releases?q=tag%3Av0&expanded=true) | The main app |
| **KomaKit Desktop** | [![Desktop](https://img.shields.io/github/v/release/krakerz/KomaKit?filter=desktop-v*&label=Desktop)](https://github.com/krakerz/KomaKit/releases?q=tag%3Adesktop-v0&expanded=true) | Linux, Windows (x86_64), and macOS (Apple Silicon), Java runtime included |
| **MyAnimeList plugin** | [![MyAnimeList](https://img.shields.io/github/v/release/krakerz/KomaKit?filter=plugin-mal-v*&label=MyAnimeList)](https://github.com/krakerz/KomaKit/releases?q=tag%3Aplugin-mal-v0&expanded=true) | Built into the Android app; the APK is only for updates |
| **AniList plugin** | [![AniList](https://img.shields.io/github/v/release/krakerz/KomaKit?filter=plugin-anilist-v*&label=AniList)](https://github.com/krakerz/KomaKit/releases?q=tag%3Aplugin-anilist-v0&expanded=true) | Built into the Android app; the APK is only for updates |
| **Fukidashi plugin** | [![Fukidashi](https://img.shields.io/github/v/release/krakerz/Fukidashi-Server?label=Fukidashi)](https://github.com/krakerz/Fukidashi-Server/releases/latest) | Optional live translation, from its own repository |

### Android

1. Open the [latest Android release](https://github.com/krakerz/KomaKit/releases?q=tag%3Av0&expanded=true) and download the APK matching your device:

| File | Device ABI |
|---|---|
| `KomaKit-v<version>-arm64-v8a.apk` | Most modern Android phones & tablets (recommended) |
| `KomaKit-v<version>-armeabi-v7a.apk` | Older 32-bit ARM devices |
| `KomaKit-v<version>-x86_64.apk` | 64-bit x86 emulators / Chromebooks |
| `KomaKit-v<version>-x86.apk` | 32-bit x86 emulators |
| `KomaKit-v<version>.apk` | Universal build (works on any ABI, larger file) |

2. Install the APK on your Android device (allow installing from your browser/file manager if prompted).
3. *(Optional)* Install external plugins such as the **Fukidashi** plugin APK from [Fukidashi-Server Releases](https://github.com/krakerz/Fukidashi-Server/releases/latest), then enable and trust it under **More → Settings → Plugins**.

### Desktop

Download the archive for your system from the [latest desktop release](https://github.com/krakerz/KomaKit/releases?q=tag%3Adesktop-v0&expanded=true) and unpack it. A Java 25 runtime is bundled, and future updates can be installed in-app from **Settings → App Updates**.

| File | How to install / start |
|---|---|
| `komakit-desktop-v<version>-linux-x86_64.tar.gz` | Run `./install.sh` inside the extracted folder (installs to `~/.local/share/komakit-desktop`, adds `~/.local/bin/komakit-desktop` and an application menu entry; uninstall with `~/.local/share/komakit-desktop/uninstall.sh`), or run `./komakit-gtk` directly. Needs GTK 4.14+ and Libadwaita 1.5+. |
| `komakit-desktop-v<version>-windows-x86_64.zip` | Extract the zip and run `komakit-gtk.exe` (keep the `.dll` files, `lib/`, `share/`, and `desktop-core-sidecar` in the same folder). |
| `komakit-desktop-v<version>-macos-arm64.zip` | Unzip and drag `KomaKit.app` into **Applications**. First launch (ad-hoc signed, not notarized): right-click → **Open**, or run `xattr -dr com.apple.quarantine /Applications/KomaKit.app`. |

If the app closes or misbehaves, attach the newest log file to your report. The folder is `%APPDATA%\KomaKit\logs` on Windows and `~/.komakit-desktop/logs` on Linux and macOS.

## Building from source

From a clean clone, with the Android SDK configured via `ANDROID_HOME` or `sdk.dir` in `local.properties`:

```bash
git clone --recurse-submodules https://github.com/krakerz/KomaKit.git
cd KomaKit
./gradlew assembleDebug
```

The plugin contract lives in [komakit-plugin-api](https://github.com/krakerz/komakit-plugin-api), linked as the `plugin-api` submodule. If you already cloned without `--recurse-submodules`, run:

```bash
git submodule update --init --recursive
```

Useful Gradle tasks:
- **Build debug APKs:** `./gradlew assembleDebug` (outputs to `app/build/outputs/apk/debug/`)
- **Compile check:** `./gradlew :app:compileDebugKotlin`
- **Formatting:** `./gradlew spotlessCheck` (`./gradlew spotlessApply` to auto-format)
- **Unit tests:** `./gradlew testDebugUnitTest`

### App keys

<details>
<summary>Configure optional tracker, Discord, and Google Drive keys</summary>

Some tracker logins (Kitsu works out of the box), Discord status, and Google Drive sync require app registrations belonging to your build and are hidden until configured. Add them to `local.properties` or `~/.gradle/gradle.properties` (never commit real values):

- **Trackers:** `komakit.mal.clientId`, `komakit.anilist.clientId`, `komakit.shikimori.clientId` + `komakit.shikimori.clientSecret`, `komakit.bangumi.clientId` + `komakit.bangumi.clientSecret`
- **Discord:** `komakit.discord.appId`
- **Google Drive:** place a Google OAuth `client_secrets.json` in `app/src/main/assets/`

</details>

### CI and releases

<details>
<summary>GitHub Actions release & signing secrets</summary>

GitHub Actions drafts an Android release from `CHANGELOG.md` on every push to `main` (`.github/workflows/build.yml`). Pull requests run the full build once, and the release workflow reuses that artifact when the merged tree matches. Desktop changes run separately in `.github/workflows/desktop-ci.yml` (Linux x86_64, Windows x86_64, and macOS Apple Silicon (`arm64`) release builds).

- **Required secrets (signing):** `SIGNING_KEY` (base64 keystore), `ALIAS`, `KEY_STORE_PASSWORD`, `KEY_PASSWORD`. Without them the release job fails instead of drafting an unsigned APK.
- **Optional secrets:** `GOOGLE_CLIENT_SECRETS_JSON` (written to `client_secrets.json`) and app keys `KOMAKIT_MAL_CLIENT_ID`, `KOMAKIT_ANILIST_CLIENT_ID`, `KOMAKIT_SHIKIMORI_CLIENT_ID`, `KOMAKIT_SHIKIMORI_CLIENT_SECRET`, `KOMAKIT_BANGUMI_CLIENT_ID`, `KOMAKIT_BANGUMI_CLIENT_SECRET`, `KOMAKIT_DISCORD_APP_ID`. Unset keys are left blank.

</details>

### Desktop app

<details>
<summary>Build and run KomaKit Desktop from source</summary>

The desktop frontend (`desktop-gtk/`, native Rust GTK4/Libadwaita over the crash-isolated `desktop-core/` JVM sidecar) is available on the [release page](https://github.com/krakerz/KomaKit/releases?q=tag%3Adesktop-v0&expanded=true).

Prebuilt Linux, Windows, and macOS Apple Silicon (`arm64`) release archives bundle a minimal `jlink` Java 25 runtime, so they run out of the box without installing Java separately. Building from source requires Rust (2024 edition), GTK **4.14+**, Libadwaita **1.5+**, `pkg-config`, and JDK **25**:

```bash
./scripts/build-desktop.sh --release --run
```

Pass `--bundle-jre` (e.g. `./scripts/build-desktop.sh --release --bundle-jre`) to embed the minimal `jlink` Java 25 runtime locally, or `--test` to run `:desktop-core:test`, `cargo fmt --check`, `cargo clippy`, and `cargo test`.

</details>

## Usage

- **Add manga sources:** Go to **Browse → Extensions** and add your Mihon-compatible extension repository.
- **Manage plugins:** Open **More → Settings → Plugins** to enable, trust, configure, check for updates, clear cache, or uninstall external plugins.
- **Use plugins in the reader:** Active reader plugins place their toggle/action buttons in the reader's bottom bar; tap an overlay box to inspect the original and translated text, and toggle overlay borders in **Reader settings** if desired.

## FAQ

**Does KomaKit work with Mihon extensions?**
Yes. KomaKit preserves `source-api` compatibility with Mihon extensions.

**Why are some trackers, Discord status, or Google Drive sync missing?**
They require app keys tied to the build you run. Official builds without those keys hide them; if you build from source, see [App keys](#app-keys).

**Are external plugins safe to install?**
External plugins cannot run until you explicitly trust them in **Settings → Plugins**, where KomaKit shows their requested capabilities and signing certificate SHA-256. In-app plugin updates also reject APKs whose signing certificate does not match the installed plugin.

**How do I build my own KomaKit plugin?**
Start from the template project and contract docs in [krakerz/komakit-plugin-api](https://github.com/krakerz/komakit-plugin-api).

## Credits

KomaKit is a standalone fork based on [Komikku](https://github.com/komikku-app/komikku) (snapshot of commit `64cfa682`, 2026-12-10, Apache-2.0 — see [LICENSE](LICENSE)), which builds on [Mihon](https://github.com/mihonapp/mihon) and [TachiyomiSY](https://github.com/jobobby04/TachiyomiSY). Thanks to all their contributors.

---

### Notes

Built and maintained with the help of AI.
