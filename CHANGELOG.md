# Changelog

All notable changes to this project are documented in this file.

## [0.9.0] — 2027-01-02

### Added
- In-app WebView now automatically forwards HTTP Basic Auth credentials from the source (such as Suwayomi, Komga, or reverse-proxied servers) for the source's own host, with a fallback sign-in dialog when credentials are missing or rejected
- Replaced crash log text dump with an anonymized diagnostic `.zip` exporter (`Settings → Advanced → Export diagnostic logs` and Crash screen) bundling device info, installed extensions/plugins, app-PID logcat, and recent app logs with automatic redaction of credentials, tokens, cookies, emails, installation IDs, personal hostnames, and private IPs

### Changed
- Simplified and recentered the KomaKit notification/store PNG icons (`main`, `debug`, and `beta`) by removing the redundant `コマキット` / `KomaKit` text beneath the `コマ` badge

### Fixed
- Library update notifications on Android 16/17 now auto-collapse into a single expandable summary card when more than 5 titles have new chapters (clearing stale per-title notifications and capping active per-title cards to 5 across consecutive runs), resize notification cover bitmaps, and load covers off the main thread
- Fixed a reader `StackOverflowError` crash when a page fails to decode (`ReaderPageImageView`)
- Fixed Android killing the app in the background (`DEPENDENCY DIED`) by closing idle log file streams after each burst and flushing pending logs on uncaught crashes
- Hardened Cloudflare WebView bypass: moved the outdated-WebView toast to the main thread, eliminated host read-lock deadlocks and stray WebViews on cancelled or failed solves, preserved clearance earned in the interactive WebView screen, handled redirected challenge hosts, and expired partitioned `cf_clearance` cookies properly
- Bumped UniFile and updated file writes across image saving (`"wt"`), CSV library export (with rollback on failure and error toast), and local source `.noxml` / cover replacement (reading the source image before truncating the target) to prevent file corruption on Android 10+
- Prevented a closed WebView or Discord login WebView whose renderer dies later from popping the user's currently active screen
- Preserved an existing library entry's `dateAdded` timestamp when merging during backup restore
- Serialized concurrent tracker operations per manga/tracker (`TrackRequestLock`) so stale or in-flight updates, refreshes, and delayed tracking jobs cannot overwrite newer tracker state or resurrect removed entries

## [Desktop 0.6.0] — 2026-12-29

### Added
- "Re-translate failed pages" button in the reader plugin toolbar (with live failed/partial count in its tooltip) and customizable `Re-translate failed pages` keyboard shortcut (`Alt+R` by default) to retry only failed or partially translated pages in the chapter, prioritizing visible pages first
- Partial-page translation support (`OverlayResult.partial`) with a clickable top-right red retry indicator on both failed and partially translated pages

## [0.8.0] — 2026-12-29

### Added
- "Re-translate failed pages" button in the reader bottom bar to retry only failed or partially translated pages in the current chapter, prioritizing visible pages first
- Partial-page translation support (`OverlayResult.partial`, `komakit-plugin-api` `0.5.0`) and tap-to-retry on the top-right red status dot for failed and partially translated pages

## [Desktop 0.5.0] — 2026-12-28

### Added
- macOS Apple Silicon (`arm64`) `.app` bundle releases (`komakit-desktop-v<version>-macos-arm64.zip`) with bundled GTK 4, Libadwaita, `gdk-pixbuf`, and minimal Java 25 runtime
- In-app self-update support for macOS `.app` bundles (using `ditto`, `.app` directory swap with rollback, and `open -n` relaunch)

### Changed
- Desktop release archives now include the version in their filenames (`komakit-desktop-v<version>-linux-x86_64.tar.gz` and `komakit-desktop-v<version>-windows-x86_64.zip`)
- In-app updater now matches both versioned (`komakit-desktop-v<version>-*`) and legacy unversioned release archive names
- Translation and overlay keyboard shortcuts (`Re-translate current page`, `Re-translate all pages`, `Toggle plugin overlay`) are now only shown in Settings and active in the reader when a reader overlay plugin (such as Fukidashi) is installed and loaded

### Fixed
- Opening a library title from an untrusted or unloaded extension no longer bypasses extension trust by lazy-loading its APK in the sidecar
- Revoking trust on an extension now immediately unloads it from the sidecar, removes its sources from Browse/Global Search, and resets the extension row to `Untrusted` / `Trust & Load`

## [Desktop 0.4.1] — 2026-12-28

### Changed
- Switched Desktop releases from early preview (`prerelease`) to standard releases
- Linux release tarball (`komakit-desktop-linux-x86_64.tar.gz`) now bundles `install.sh`, `uninstall.sh`, `rie_zel.komakit.desktop.desktop`, app icon (`rie_zel.komakit.desktop.svg`), `INSTALL.txt`, and `LICENSE` for one-command installation into `~/.local`
- Windows release zip (`komakit-desktop-windows-x86_64.zip`) now bundles `INSTALL.txt` and `LICENSE`

### Fixed
- Stepping past the first or last page in `Single page` and `Webtoon` modes now advances to the previous/next chapter (matching `Double page` mode)
- Bottom-bar `Prev Ch` / `Next Ch` buttons now swap labels, actions, and sensitivity with reading direction (`R → L` vs `L → R`), matching the adjacent page buttons
- Zoom (`+`/`-`/`0`, `Ctrl+Scroll`, double-click) now works in `Webtoon` mode with `Original` scaling (previously ignored zoom)
- Switching reading mode to `Auto` mid-chapter now re-runs aspect-ratio detection instead of keeping a stale detected mode

## [Desktop 0.4.0] — 2026-12-27

### Added
- Library filters (`Unread`, `Downloaded`, `Completed`), extended sorting (`Unread count`, `Latest chapter`), unread/downloaded cover badges, and a "No matching titles" reset state
- Library multi-select mode (`Select` toggle or `Ctrl+Click`) with bulk actions for Categories, Mark Read/Unread, Download Unread, and Remove
- Chapter filters (`Unread`, `Downloaded`, `Bookmarked`, scanlator), chapter bookmarks, per-chapter "Mark previous as read/unread" and "Delete download", and chapter multi-select bulk actions on Details
- Per-manga reader overrides (`Reader Settings` for reading mode, direction, and scaling) and custom cover picker with reset
- Automatic/scheduled background library updates (`Off`, `On startup`, `Every 6/12/24 hours` in Settings → Library Updates) with persisted recent updates in the Updates view
- Startup auto-check toggles for extension and plugin updates (`Settings → Extension & Plugin Updates`) with live numeric update badges on **Extensions** and **Plugins** in the sidebar
- Category options in `Settings → Categories`: **Hide Default category** toggle (hides the `Default` tab in Library) and **Default category for new titles** dropdown (automatically assigns newly added manga to the chosen category), plus a refreshed tag/label category icon
- Source migration dialog (`Migrate` on Details) to move a library title to another installed source while transferring categories, read progress, bookmarks, reader overrides, and custom cover
- Reader page scrubber slider in the bottom bar (with RTL support), in-reader `Chapters` jump popover, two-page spread `Offset` toggle, and page actions (`Save current page…` / `Copy current page`)
- Reader zoom & pan (`−`/`100%`/`+` controls, `Ctrl+Scroll`, double-click zoom toggle, drag-to-pan when zoomed, and `+`/`-`/`0` keys), reader background color (`Dark` / `Black` / `Gray` / `White`), and configurable webtoon side padding (`0%`–`25%`) in both the reader menu and Settings → Reader
- Extension Info & Source Settings right-hand pane for loaded extensions (matching Android's per-source/per-language enable/disable toggles, `Enable All` / `Disable All`, quick language filter, and per-source settings with in-pane navigation, categories, switches/checkboxes, lists, multi-select lists, text entries, clickable action rows, and `%s` summary formatting); disabled sources are hidden from Browse, Global Search, and Migrate
- Compact Extension Repos layout: moved repo URL management and configured repository list into a `Repos (N)` dialog so the searchable catalog always keeps full vertical space, and separated available extension updates into a dedicated top "Updates available (N)" section with single-click `Update` and `Update All`
- "Re-translate all pages in chapter" button in the reader plugin toolbar (prioritizing visible pages first), customizable `Re-translate all pages` keyboard shortcut (`Shift+R` by default in Settings → Keyboard Shortcuts), and click-to-retry on failed translation status dots

### Changed
- Full-app desktop redesign (`ink-charcoal` palette `#0d0e11`–`#292d37` with muted persimmon `#df8b57` accent, `4px` corners everywhere, flat borderless standalone rows replacing `boxed-list` cards and `999px` pills, grouped `220px` sidebar with `3px` active indicator bar, constant-height `48px` header bar, tabular numerals across all counts/versions/stats, `2px` reading-progress edge bar on library covers, and a flat Details spotlight header with uniform-height chapter rows)
- Plugin Settings, Extension Info, and Browse's Extension Settings now open in the non-dimmed right-hand side pane (replacing the Details pane when open) instead of dimmed modal popups
- Removed redundant `Continue` / `Re-read` buttons and `Done` badges from History rows, removed the redundant `Downloaded` badge from completed Downloads rows, and matched the Browse `18+` toolbar tag height to adjacent dropdowns
- Plugin overlay borders around translated text boxes are now disabled by default (matching the Android app; still toggleable in Settings → Reader)
- Restyled library cover unread, downloaded, and selection badges as crisp `4px`-corner dark segmented tags with tabular numerals
- Moved the reader `Chapters` button into the right-side reader toolbar (left of the plugin/mode controls) and redesigned its popover as a flat dark `4px`-corner sheet with tabular chapter counts, inline search filtering, auto-scroll to the active chapter, and uniform single-line rows

### Fixed
- Pressing `Escape` in the translation box dialog now closes it reliably even after clicking "Re-translate"
- Two-page spread now translates and re-translates both visible pages together (fixing raw extension `page.index` mismatches), renders both pages flush edge-to-edge with no center gap in `Fit page` mode, preserves force-refresh for still-decoding pages, and automatically retries once on transient translation plugin failures
- Automatic chapter-wide translation (`prefetch_chapter` plugin setting, e.g. Fukidashi's "Translate whole chapter") now prefetches and translates all pages in the chapter in single-page and two-page spread modes as well as webtoon mode, prioritizing visible pages first
- Resuming a chapter from History (or opening a single-chapter view on a cold cache) now loads or hydrates the full chapter list in the background so Prev/Next Chapter navigation and the in-reader Chapters jump list work properly

## [Desktop 0.3.0] — 2026-12-27

### Added
- Collapsible sidebar toggle button in the top-left header bar (`F9` by default) that auto-collapses into an overlay drawer while reading
- Full-width single-window reader that stays parked in the background when switching to another menu, with a "Reader" button in the header bar to jump right back
- Customizable keyboard shortcuts in Settings → Keyboard Shortcuts (with modifier combos, conflict reassignment, and reset to defaults) for pages, chapters (`Shift+Left` / `Shift+Right`), re-translating the current page, toggling plugin overlays, toggling the sidebar, fullscreen, and closing the reader
- In-app self-updater from published `desktop-v*` GitHub releases (startup check, Settings → App Updates, full Markdown release notes, SHA-256 verification, rollback on failure, and clean restart)

### Fixed
- Saving a plugin setting or uninstalling a plugin no longer shows a reply decoding error

## [Desktop 0.2.0] — 2026-12-27

### Added
- Log files that also record crashes, with a button to open their folder (Settings → Troubleshooting)

### Fixed
- Windows: the app no longer crashes at start on some PCs with a real graphics card
- Windows: no terminal window opens next to the app anymore
- Windows: `komakit-gtk.exe` has the KomaKit icon

## [0.7.1] — 2026-12-27

### Changed
- App updates go straight to the newest version instead of one version at a time, and show the notes of every version in between

### Fixed
- App and plugin update checks only look at their own releases, so a desktop or plugin release can no longer hide an app update
- Desktop: the Windows download includes the GTK libraries it needs to start (desktop 0.1.1)

## [0.7.0] — 2026-12-27

### Added
- Custom schedule for automatic library updates: choose one or more times of day and the weekdays (Settings → Library → Automatic updates → Custom)
- Optional "Exact time" setting that starts scheduled updates right at the set time (needs the "Alarms & reminders" permission)

## [0.6.0] — 2026-12-22

### Added
- Desktop app for Linux and Windows (GTK) that runs the same extension and plugin APKs as the phone
- Desktop: library, Browse, global search and extension repositories
- Desktop: reader with webtoon mode, downloads, history, updates and statistics
- Desktop: covers in Browse and Library use the full window width, and Browse no longer repeats the source name under each title
- Desktop: local source for folders, .cbz files and loose images
- Desktop: chapter release dates
- Desktop: 18+ tag on extensions and sources
- Desktop: search in the source list
- Desktop: support for extensions that draw text pages, unscramble WebP pages or use Android dialogs and input fields
- Desktop: support for extensions that load a page in a WebView, run JavaScript or deliver chapters as PDF
- Desktop: when a site wants to check your browser, KomaKit opens the check in a browser window and then loads the page (needs Chromium, Chrome, Edge, Brave, Vivaldi or Opera)
- Desktop: "Open site in browser" for sources that need a login
- Per-plugin "Auto-enable categories" setting for reader overlay plugins (empty = all categories; outside selected categories the button stays visible and starts off)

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
