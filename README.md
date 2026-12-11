# KomaKit

Standalone Komikku-based manga reader with a modular plugin architecture.

## Description

KomaKit forks Komikku as an independent base and introduces a unified plugin API (`komakit-plugin-api`) that supports both:

- **Bundled feature modules** — toggleable at runtime (lazy-initialized) for built-in capabilities such as Discord RPC, hentai/NSFW extras, and additional tracking packs.
- **External `.apk` plugins** — installed separately and bridged via Android bound `Service` (AIDL/IPC), starting with a **Fukidashi** live-translation plugin using inpainting-style interactive overlays.

## Status

Step 1 done: the Komikku base is imported and rebranded (applicationId `rie_zel.komakit`, version 0.1.0). The plugin architecture is not implemented yet.

Based on Komikku commit 64cfa682 (2026-12-10), a one-time snapshot with no upstream tracking. Apache-2.0, see LICENSE.

## Building from source

Requirements: JDK 21 and the Android SDK (set `ANDROID_HOME` or `sdk.dir` in `local.properties`).

```
./gradlew assembleDebug
```

Formatting check: `./gradlew spotlessCheck` (`spotlessApply` to fix).

## Credits

KomaKit is based on [Komikku](https://github.com/komikku-app/komikku) (snapshot of commit 64cfa682, 2026-12-10, Apache-2.0, see LICENSE), which builds on [Mihon](https://github.com/mihonapp/mihon) and [TachiyomiSY](https://github.com/jobobby04/TachiyomiSY). Thanks to all their contributors.

---

### Notes

Built and maintained with the help of AI.
