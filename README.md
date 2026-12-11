# KomaKit

Standalone Komikku-based manga reader with a modular plugin architecture.

## Description

KomaKit forks Komikku as an independent base and introduces a unified plugin API (`komakit-plugin-api`) that supports both:

- **Bundled feature modules** — toggleable at runtime (lazy-initialized) for built-in capabilities such as Discord RPC, NSFW extras, and additional tracking packs.
- **External `.apk` plugins** — installed separately and bridged via Android bound `Service` (AIDL/IPC), starting with a **Fukidashi** live-translation plugin using inpainting-style interactive overlays.

## Status

Step 1 done: the Komikku base is imported and rebranded (applicationId `rie_zel.komakit`, version 0.1.0). The plugin architecture is not implemented yet.

Based on Komikku commit 64cfa682 (2026-12-10), a one-time snapshot with no upstream tracking. Apache-2.0, see LICENSE.

## Building from source

Requirements: JDK 21–25 and the Android SDK (set `ANDROID_HOME` or `sdk.dir` in `local.properties`).

```
./gradlew assembleDebug
```

Formatting check: `./gradlew spotlessCheck` (`spotlessApply` to fix).

### App keys

Tracker logins, Discord status and Google Drive sync need KomaKit's own app registrations and are hidden until set. Set them in `local.properties` or `~/.gradle/gradle.properties` (never commit real values):

- Trackers: `komakit.mal.clientId`, `komakit.anilist.clientId`, `komakit.kitsu.clientId` + `komakit.kitsu.clientSecret`, `komakit.shikimori.clientId` + `komakit.shikimori.clientSecret`, `komakit.bangumi.clientId` + `komakit.bangumi.clientSecret`
- Discord: `komakit.discord.appId`
- Google Drive: a Google OAuth `client_secrets.json` in `app/src/main/assets/` (CI writes it from the `GOOGLE_CLIENT_SECRETS_JSON` secret)

## Credits

KomaKit is based on [Komikku](https://github.com/komikku-app/komikku) (snapshot of commit 64cfa682, 2026-12-10, Apache-2.0, see LICENSE), which builds on [Mihon](https://github.com/mihonapp/mihon) and [TachiyomiSY](https://github.com/jobobby04/TachiyomiSY). Thanks to all their contributors.

---

### Notes

Built and maintained with the help of AI.
