//! The app's icons (Lucide, converted to fills; see scripts/update-icons.sh),
//! embedded in the binary and added to the icon theme at startup. Their `kk-`
//! names leave GTK's and libadwaita's own icons untouched.

use gtk4::gdk;
use std::io;
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// Writes the icons under `home` and adds that folder to the icon theme.
/// A failure only costs the icons, so it is logged and not returned.
pub fn install(home: &Path) {
    let dir = home.join("icons");
    if let Err(e) = write_icons(&dir) {
        tracing::warn!("couldn't install the icons: {e}");
        return;
    }
    if let Some(display) = gdk::Display::default() {
        gtk4::IconTheme::for_display(&display).add_search_path(&dir);
    }
}

fn write_icons(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, svg) in ICONS {
        let path = dir.join(format!("{name}.svg"));
        // Unchanged files are left alone so the theme doesn't rescan them.
        if std::fs::read(&path).ok().as_deref() != Some(*svg) {
            std::fs::write(path, svg)?;
        }
    }
    Ok(())
}

/// Maps a plugin-provided Lucide icon hint to an embedded `kk-*-symbolic` icon name.
#[must_use]
pub fn plugin_action_icon_name(lucide: Option<&str>) -> &'static str {
    match lucide.map(str::trim).unwrap_or_default() {
        "languages" | "translate" | "globe" => "kk-languages-symbolic",
        "sparkles" | "wand" | "wand-sparkles" => "kk-sparkles-symbolic",
        "eye" => "kk-eye-symbolic",
        "eye-off" => "kk-eye-off-symbolic",
        "copy" => "kk-copy-symbolic",
        "refresh-cw" | "rotate-cw" => "kk-refresh-symbolic",
        "shield-alert" => "kk-shield-alert-symbolic",
        "plugin" | "puzzle" => "kk-plugin-symbolic",
        _ => "kk-languages-symbolic",
    }
}

#[cfg(test)]
mod tests {
    use super::{ICONS, plugin_action_icon_name};

    #[test]
    fn every_icon_name_in_the_ui_is_embedded() {
        let sources = [
            include_str!("../main.rs"),
            include_str!("browse.rs"),
            include_str!("details.rs"),
            include_str!("downloads.rs"),
            include_str!("global_search.rs"),
            include_str!("history.rs"),
            include_str!("icons.rs"),
            include_str!("library.rs"),
            include_str!("markdown.rs"),
            include_str!("plugin_overlay.rs"),
            include_str!("plugins.rs"),
            include_str!("reader.rs"),
            include_str!("settings.rs"),
            include_str!("updates.rs"),
            include_str!("webtoon.rs"),
        ];
        for name in sources
            .iter()
            .flat_map(|source| source.split('"'))
            .filter(|part| part.starts_with("kk-") && part.ends_with("-symbolic"))
        {
            assert!(
                ICONS.iter().any(|(icon, _)| *icon == name),
                "{name} is not in data/icons"
            );
        }
    }

    #[test]
    fn plugin_icons_are_embedded() {
        let required = [
            "kk-languages-symbolic",
            "kk-eye-symbolic",
            "kk-eye-off-symbolic",
            "kk-copy-symbolic",
            "kk-sparkles-symbolic",
            "kk-shield-alert-symbolic",
        ];
        for name in required {
            assert!(
                ICONS.iter().any(|(icon, _)| *icon == name),
                "{name} missing from ICONS"
            );
        }
        for hint in [
            Some("languages"),
            Some("translate"),
            Some("globe"),
            Some("sparkles"),
            Some("wand"),
            Some("wand-sparkles"),
            Some("eye"),
            Some("eye-off"),
            Some("copy"),
            Some("refresh-cw"),
            Some("rotate-cw"),
            Some("shield-alert"),
            Some("plugin"),
            Some("puzzle"),
            Some("unknown"),
            None,
        ] {
            let name = plugin_action_icon_name(hint);
            assert!(
                ICONS.iter().any(|(icon, _)| *icon == name),
                "hint {hint:?} mapped to missing icon {name}"
            );
        }
    }
}
