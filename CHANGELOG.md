# Changelog

All notable changes to this project are documented in this file.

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
