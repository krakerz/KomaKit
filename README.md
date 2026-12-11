# KomaKit

A standalone manga reader for Android, based on Komikku, with a plugin system.

## Description

Manga readers tend to ship every extra (translation, tracking, status integrations) inside the app or not at all. KomaKit takes Komikku as its base and adds a plugin layer: extras can be switched on or off, trusted or not, and show up in the reader as an overlay and toolbar buttons instead of being hard-wired into it.

## Features

- Everything the Komikku base offers: library, sources via Mihon-compatible extensions, reader (paged and webtoon), downloads, tracking
- Plugins: Settings → Plugins lists built-in and installed plugins, each with on/off, trust and its own settings
- Reader overlay for plugins in paged and webtoon modes, with an on/off button and tap-to-inspect
- Plugin buttons in the reader's bottom bar
- Tracker logins, Discord status and Google Drive sync through your own app keys (see [App keys](#app-keys))
- In-app update check against this repository's GitHub Releases

Planned: a Fukidashi live-translation plugin and novel support. Neither is in the app yet.

## Dependencies

### Runtime

- Android 8.0 (API 26) or newer

### Build

- JDK 21–25
- Android SDK with platform 37.2 (`compileSdk`) and the NDK listed in `gradle/mihon.versions.toml`

## Installation

Download the APK for your device's ABI (`arm64-v8a` for most phones, `armeabi-v7a`, `x86`, `x86_64`) from [GitHub Releases](https://github.com/krakerz/KomaKit/releases). `KomaKit-v<version>.apk` without an ABI suffix is the universal build.

## Building from source

From a clean clone, with the Android SDK found through `ANDROID_HOME` or `sdk.dir` in `local.properties`:

```
git clone --recurse-submodules https://github.com/krakerz/KomaKit.git
cd KomaKit
./gradlew assembleDebug
```

The plugin API lives in its own repository, [komakit-plugin-api](https://github.com/krakerz/komakit-plugin-api), linked as the `plugin-api` submodule; in an existing clone run `git submodule update --init`. The debug APKs end up in `app/build/outputs/apk/debug/`. Formatting check: `./gradlew spotlessCheck` (`spotlessApply` to fix). Unit tests: `./gradlew testDebugUnitTest`.

### App keys

Some tracker logins (Kitsu works out of the box), Discord status and Google Drive sync need KomaKit's own app registrations and are hidden until set. Set them in `local.properties` or `~/.gradle/gradle.properties` (never commit real values):

- Trackers: `komakit.mal.clientId`, `komakit.anilist.clientId`, `komakit.shikimori.clientId` + `komakit.shikimori.clientSecret`, `komakit.bangumi.clientId` + `komakit.bangumi.clientSecret`
- Discord: `komakit.discord.appId`
- Google Drive: a Google OAuth `client_secrets.json` in `app/src/main/assets/`

### CI and releases

GitHub Actions drafts a release from `CHANGELOG.md` on every push to `main` (`.github/workflows/`), and pull requests run the same build once, which the release reuses when the merged tree matches.

- Required secrets (signing): `SIGNING_KEY` (base64 keystore), `ALIAS`, `KEY_STORE_PASSWORD`, `KEY_PASSWORD`. Without them the release job fails instead of drafting an unsigned APK.
- Optional secrets: `GOOGLE_CLIENT_SECRETS_JSON` (written to `client_secrets.json`) and the app keys `KOMAKIT_MAL_CLIENT_ID`, `KOMAKIT_ANILIST_CLIENT_ID`, `KOMAKIT_SHIKIMORI_CLIENT_ID`, `KOMAKIT_SHIKIMORI_CLIENT_SECRET`, `KOMAKIT_BANGUMI_CLIENT_ID`, `KOMAKIT_BANGUMI_CLIENT_SECRET`, `KOMAKIT_DISCORD_APP_ID`. A key that isn't set is simply left blank.

## Usage

- Add sources through extension repositories (Browse → Extensions), as in Mihon.
- Turn plugins on, trust them and change their settings under Settings → Plugins; in the reader, plugin buttons sit in the bottom bar.

## FAQ

**Why are some trackers, Discord status or Google Drive sync missing?**
They need app keys that belong to the build you run. Official builds without keys hide them; when building yourself, see [App keys](#app-keys).

**Does it work with Mihon extensions?**
Yes, KomaKit keeps Komikku's extension support.

## Credits

KomaKit is based on [Komikku](https://github.com/komikku-app/komikku) (snapshot of commit 64cfa682, 2026-12-10, Apache-2.0, see LICENSE), which builds on [Mihon](https://github.com/mihonapp/mihon) and [TachiyomiSY](https://github.com/jobobby04/TachiyomiSY). Thanks to all their contributors.

---

### Notes

Built and maintained with the help of AI.
