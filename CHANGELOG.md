# Changelog

All notable changes to this project are documented in this file.

## [0.5.1] — 2026-12-15

### Fixed
- Reader crash (`UninitializedPropertyAccessException`) when chapter overlay prefetch finished before job assignment
- Reader overlay pages failing with a red error dot (`Cancelled`) when resuming partial progress or advancing to Page 1 of the next chapter

## [0.5.0] — 2026-12-14

### Added
- Re-translate action in the reader page actions sheet (long-press a page) to retry/re-translate that page

### Fixed
- Page 1 getting stuck as failed (`Cancelled`) when opening already-downloaded chapters with overlay plugins

## [0.4.0] — 2026-12-14

### Added
- Whole-chapter plugin overlay prefetch when enabled by a plugin (`prefetch_chapter`) with chapter-scoped cancellation
- Compact circular progress ring around the reader's top-right overlay status dot while prefetching or processing
- Installed plugins and their settings in Settings search

## [0.3.1] — 2026-12-14

### Fixed
- Native crash when reading downloaded CBZ/archive chapters
- Markdown formatting in the plugin changelog popup

## [0.3.0] — 2026-12-13

### Added
- Built-in MyAnimeList and AniList tracking plugins in Settings → Plugins with optional custom OAuth Client ID settings

## [0.2.1] — 2026-12-12

### Fixed
- Refresh button in Settings → Plugins now also checks for plugin updates

## [0.2.0] — 2026-12-12

### Added
- Reader option to show or hide plugin overlay borders
- Clear cache action for plugins (per plugin in Settings → Plugins and Plugin settings, plus Clear all caches)
- Uninstall action for external plugins in Settings → Plugins

## [0.1.0] — 2026-12-11

### Added
- Initial KomaKit build based on Komikku 1.14.2
- Plugins: Settings → Plugins lists built-in and installed plugins, with on/off, trust and their own settings
- Reader overlay for plugins (e.g. live translation) in paged and webtoon modes, with an on/off button and tap-to-inspect
- Plugin buttons in the reader's bottom bar
- Plugins can show their own rendered text images in the reader overlay
- Reader overlays refresh when a plugin's toolbar toggle changes
- Check for and install updates of known external plugins (Fukidashi)

### Changed
- KomaKit name, links and update checks replace Komikku's
- New KomaKit app icon and logo
- Tracker logins, Discord status and Google Drive sync need KomaKit's own app keys and are hidden until set
