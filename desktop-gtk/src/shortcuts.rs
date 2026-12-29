//! Customizable keyboard shortcuts and key-combo parsing/matching.

use gtk4::gdk;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Map of per-action overrides stored in [`crate::model::AppPrefs`].
///
/// Missing key means use the action's default binding, `Some(None)` means
/// explicitly unbound, and `Some(Some(s))` stores a canonical combo string.
pub type ShortcutOverrides = BTreeMap<ShortcutAction, Option<String>>;

/// Context in which a shortcut is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutScope {
    Reader,
    Window,
}

/// Bindable keyboard actions across the desktop app and reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutAction {
    PrevPage,
    NextPage,
    PrevChapter,
    NextChapter,
    RetranslatePage,
    RetranslateAll,
    RetranslateFailed,
    ToggleOverlay,
    ToggleSidebar,
    ToggleFullscreen,
    CloseReader,
}

impl ShortcutAction {
    /// All bindable actions in Settings display order.
    pub const ALL: &'static [Self] = &[
        Self::PrevPage,
        Self::NextPage,
        Self::PrevChapter,
        Self::NextChapter,
        Self::RetranslatePage,
        Self::RetranslateAll,
        Self::RetranslateFailed,
        Self::ToggleOverlay,
        Self::ToggleSidebar,
        Self::ToggleFullscreen,
        Self::CloseReader,
    ];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::PrevPage => "Previous page",
            Self::NextPage => "Next page",
            Self::PrevChapter => "Previous chapter",
            Self::NextChapter => "Next chapter",
            Self::RetranslatePage => "Re-translate current page",
            Self::RetranslateAll => "Re-translate all pages",
            Self::RetranslateFailed => "Re-translate failed pages",
            Self::ToggleOverlay => "Toggle plugin overlay",
            Self::ToggleSidebar => "Toggle sidebar",
            Self::ToggleFullscreen => "Toggle fullscreen",
            Self::CloseReader => "Close reader / Back",
        }
    }

    #[must_use]
    pub fn subtitle(self) -> Option<&'static str> {
        match self {
            Self::PrevPage => Some("Left in L→R, next in R→L"),
            Self::NextPage => Some("Right in L→R, previous in R→L"),
            Self::RetranslatePage => Some("Re-runs active translation plugins on visible pages"),
            Self::RetranslateAll => {
                Some("Re-runs active translation plugins on every page in the chapter")
            }
            Self::RetranslateFailed => {
                Some("Re-runs active translation plugins on failed or partial pages in the chapter")
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn default_str(self) -> &'static str {
        match self {
            Self::PrevPage => "Left",
            Self::NextPage => "Right",
            Self::PrevChapter => "Shift+Left",
            Self::NextChapter => "Shift+Right",
            Self::RetranslatePage => "r",
            Self::RetranslateAll => "Shift+r",
            Self::RetranslateFailed => "Alt+r",
            Self::ToggleOverlay => "o",
            Self::ToggleSidebar => "F9",
            Self::ToggleFullscreen => "F11",
            Self::CloseReader => "Escape",
        }
    }

    #[must_use]
    pub fn default_combo(self) -> KeyCombo {
        KeyCombo::parse(self.default_str()).expect("built-in default shortcut must parse")
    }

    #[must_use]
    pub fn scope(self) -> ShortcutScope {
        match self {
            Self::ToggleSidebar | Self::ToggleFullscreen => ShortcutScope::Window,
            Self::PrevPage
            | Self::NextPage
            | Self::PrevChapter
            | Self::NextChapter
            | Self::RetranslatePage
            | Self::RetranslateAll
            | Self::RetranslateFailed
            | Self::ToggleOverlay
            | Self::CloseReader => ShortcutScope::Reader,
        }
    }

    /// Returns `true` when this shortcut requires an installed and loaded
    /// reader overlay plugin (such as Fukidashi) to be shown or active.
    #[must_use]
    pub const fn requires_overlay_plugin(self) -> bool {
        matches!(
            self,
            Self::RetranslatePage
                | Self::RetranslateAll
                | Self::RetranslateFailed
                | Self::ToggleOverlay
        )
    }
}

/// Normalized keyboard shortcut combination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl KeyCombo {
    /// Parses a shortcut string such as `"Shift+Left"` or `"Ctrl+Alt+r"`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let raw_key = parts.pop()?;
        if raw_key.is_empty() {
            return None;
        }
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        for part in parts {
            if part.is_empty() {
                return None;
            }
            if part.eq_ignore_ascii_case("ctrl") {
                ctrl = true;
            } else if part.eq_ignore_ascii_case("alt") {
                alt = true;
            } else if part.eq_ignore_ascii_case("shift") {
                shift = true;
            } else {
                return None;
            }
        }
        let key = normalize_key_name(raw_key);
        Some(Self {
            ctrl,
            alt,
            shift,
            key,
        })
    }

    /// Serializes this combo to its canonical storage format (e.g. `"Shift+Left"`).
    #[must_use]
    pub fn to_canonical(&self) -> String {
        let mut parts = Vec::with_capacity(4);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.push(&self.key);
        parts.join("+")
    }

    /// Formats this combo for display in the Settings UI (e.g. `"Shift + ←"`).
    #[must_use]
    pub fn display_label(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(4);
        if self.ctrl {
            parts.push("Ctrl".to_owned());
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        parts.push(friendly_key_label(&self.key));
        parts.join(" + ")
    }

    /// Converts a GDK key press event into a normalized [`KeyCombo`].
    ///
    /// Returns `None` for bare modifier keys or unnamed keys.
    #[must_use]
    pub fn from_gdk(key: gdk::Key, state: gdk::ModifierType) -> Option<Self> {
        if is_bare_modifier(key) {
            return None;
        }
        let mods = state
            & (gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SHIFT_MASK);
        let name = if key.to_unicode().is_some_and(|c| c.is_ascii_alphabetic()) {
            key.to_lower().name()?
        } else {
            key.name()?
        };
        if name.is_empty() {
            return None;
        }
        Some(Self {
            ctrl: mods.contains(gdk::ModifierType::CONTROL_MASK),
            alt: mods.contains(gdk::ModifierType::ALT_MASK),
            shift: mods.contains(gdk::ModifierType::SHIFT_MASK),
            key: normalize_key_name(&name),
        })
    }

    /// Returns `true` when no Ctrl, Alt, or Shift modifier is held.
    #[must_use]
    pub fn has_no_modifiers(&self) -> bool {
        !self.ctrl && !self.alt && !self.shift
    }

    /// Returns `true` when the key is a function key (`F1` through `F24`).
    #[must_use]
    pub fn is_function_key(&self) -> bool {
        match self.key.as_str().strip_prefix('F') {
            Some(rest) if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) => {
                !rest.starts_with('0') && rest.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n))
            }
            _ => false,
        }
    }
}

fn normalize_key_name(raw: &str) -> String {
    let mut chars = raw.chars();
    if let (Some(ch), None) = (chars.next(), chars.next())
        && ch.is_ascii_alphabetic()
    {
        return ch.to_ascii_lowercase().to_string();
    }
    raw.to_owned()
}

fn friendly_key_label(key: &str) -> String {
    match key {
        "Left" => "←".to_owned(),
        "Right" => "→".to_owned(),
        "Up" => "↑".to_owned(),
        "Down" => "↓".to_owned(),
        "space" | "Space" => "Space".to_owned(),
        "Escape" => "Esc".to_owned(),
        "Page_Down" => "PgDn".to_owned(),
        "Page_Up" => "PgUp".to_owned(),
        "bracketleft" => "[".to_owned(),
        "bracketright" => "]".to_owned(),
        other => {
            let mut chars = other.chars();
            if let (Some(ch), None) = (chars.next(), chars.next())
                && ch.is_ascii_lowercase()
            {
                return ch.to_ascii_uppercase().to_string();
            }
            other.to_owned()
        }
    }
}

fn is_bare_modifier(key: gdk::Key) -> bool {
    matches!(
        key,
        gdk::Key::Shift_L
            | gdk::Key::Shift_R
            | gdk::Key::Control_L
            | gdk::Key::Control_R
            | gdk::Key::Alt_L
            | gdk::Key::Alt_R
            | gdk::Key::Super_L
            | gdk::Key::Super_R
            | gdk::Key::Meta_L
            | gdk::Key::Meta_R
            | gdk::Key::ISO_Level3_Shift
            | gdk::Key::Caps_Lock
            | gdk::Key::Num_Lock
            | gdk::Key::Hyper_L
            | gdk::Key::Hyper_R
    )
}

/// Returns the effective binding for `action`, falling back to its default when absent.
#[must_use]
pub fn binding(overrides: &ShortcutOverrides, action: ShortcutAction) -> Option<KeyCombo> {
    match overrides.get(&action) {
        None => Some(action.default_combo()),
        Some(None) => None,
        Some(Some(s)) => KeyCombo::parse(s),
    }
}

/// Finds the action in `scope` bound to `combo`, if any.
#[must_use]
pub fn lookup(
    overrides: &ShortcutOverrides,
    combo: &KeyCombo,
    scope: ShortcutScope,
) -> Option<ShortcutAction> {
    lookup_for_scope(overrides, combo, scope, true)
}

/// Finds the action in `scope` bound to `combo`, skipping overlay-plugin actions
/// when `overlay_available` is `false`.
#[must_use]
pub fn lookup_for_scope(
    overrides: &ShortcutOverrides,
    combo: &KeyCombo,
    scope: ShortcutScope,
    overlay_available: bool,
) -> Option<ShortcutAction> {
    ShortcutAction::ALL
        .iter()
        .copied()
        .filter(|a| a.scope() == scope && (overlay_available || !a.requires_overlay_plugin()))
        .find(|&a| binding(overrides, a).as_ref() == Some(combo))
}

/// Returns `true` if any active action uses `combo`, ignoring overlay-plugin
/// actions when `overlay_available` is `false`.
#[must_use]
pub fn is_claimed_with(
    overrides: &ShortcutOverrides,
    combo: &KeyCombo,
    overlay_available: bool,
) -> bool {
    ShortcutAction::ALL
        .iter()
        .copied()
        .filter(|a| overlay_available || !a.requires_overlay_plugin())
        .any(|a| binding(overrides, a).as_ref() == Some(combo))
}

/// Sets or clears the binding for `action`.
///
/// If another action already uses `combo`, that conflicting action is explicitly
/// unbound (`Some(None)`) and returned. Setting `combo` equal to `action`'s default
/// removes its override entry to keep persisted prefs compact.
pub fn set_binding(
    overrides: &mut ShortcutOverrides,
    action: ShortcutAction,
    combo: Option<KeyCombo>,
) -> Option<ShortcutAction> {
    let mut conflict = None;
    if let Some(ref c) = combo {
        for &other in ShortcutAction::ALL {
            if other != action && binding(overrides, other).as_ref() == Some(c) {
                overrides.insert(other, None);
                conflict = Some(other);
            }
        }
    }
    match combo {
        Some(c) if c == action.default_combo() => {
            overrides.remove(&action);
        }
        Some(c) => {
            overrides.insert(action, Some(c.to_canonical()));
        }
        None => {
            overrides.insert(action, None);
        }
    }
    conflict
}

/// Restores `action` to its default binding, unbinding any conflicting action.
pub fn reset_action(
    overrides: &mut ShortcutOverrides,
    action: ShortcutAction,
) -> Option<ShortcutAction> {
    set_binding(overrides, action, Some(action.default_combo()))
}

/// Removes all custom shortcut overrides.
pub fn reset_all(overrides: &mut ShortcutOverrides) {
    overrides.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AppPrefs;

    #[test]
    fn parse_canonical_display_round_trips() {
        let cases = [
            ("Left", "Left", "←"),
            ("Shift+Left", "Shift+Left", "Shift + ←"),
            ("Ctrl+Alt+r", "Ctrl+Alt+r", "Ctrl + Alt + R"),
            ("R", "r", "R"),
            ("Down", "Down", "↓"),
            ("F11", "F11", "F11"),
            (
                "ctrl + shift + Escape",
                "Ctrl+Shift+Escape",
                "Ctrl + Shift + Esc",
            ),
            ("Page_Down", "Page_Down", "PgDn"),
            ("Page_Up", "Page_Up", "PgUp"),
            ("space", "space", "Space"),
        ];
        for (input, canonical, display) in cases {
            let combo = KeyCombo::parse(input)
                .unwrap_or_else(|| panic!("expected valid combo for {input:?}"));
            assert_eq!(combo.to_canonical(), canonical, "canonical for {input:?}");
            assert_eq!(combo.display_label(), display, "display for {input:?}");
            assert_eq!(KeyCombo::parse(canonical), Some(combo));
        }

        for invalid in ["", "   ", "Ctrl+", "+Left", "Meta+a", "Super+x", "Ctrl++a"] {
            assert_eq!(
                KeyCombo::parse(invalid),
                None,
                "expected invalid combo for {invalid:?}"
            );
        }
    }

    #[test]
    fn defaults_parse_and_have_no_duplicates() {
        let mut seen = Vec::new();
        for &action in ShortcutAction::ALL {
            let combo = action.default_combo();
            assert!(
                !seen.contains(&combo),
                "duplicate default combo {} on {:?}",
                combo.to_canonical(),
                action
            );
            seen.push(combo);
        }
    }

    #[test]
    fn set_binding_resolves_conflicts_and_cleans_defaults() {
        let mut overrides = ShortcutOverrides::new();
        let right = KeyCombo::parse("Right").expect("Right parses");

        let conflict = set_binding(
            &mut overrides,
            ShortcutAction::RetranslatePage,
            Some(right.clone()),
        );
        assert_eq!(conflict, Some(ShortcutAction::NextPage));
        assert_eq!(
            binding(&overrides, ShortcutAction::RetranslatePage),
            Some(right)
        );
        assert_eq!(binding(&overrides, ShortcutAction::NextPage), None);

        // Restoring default removes override entry.
        let r = KeyCombo::parse("r").expect("r parses");
        let conflict = set_binding(&mut overrides, ShortcutAction::RetranslatePage, Some(r));
        assert_eq!(conflict, None);
        assert!(!overrides.contains_key(&ShortcutAction::RetranslatePage));
    }

    #[test]
    fn unbind_does_not_fall_back_to_default() {
        let mut overrides = ShortcutOverrides::new();
        let conflict = set_binding(&mut overrides, ShortcutAction::ToggleOverlay, None);
        assert_eq!(conflict, None);
        assert_eq!(binding(&overrides, ShortcutAction::ToggleOverlay), None);
        assert_eq!(overrides.get(&ShortcutAction::ToggleOverlay), Some(&None));
    }

    #[test]
    fn reset_action_and_reset_all_restore_defaults() {
        let mut overrides = ShortcutOverrides::new();
        let f9 = KeyCombo::parse("F9").expect("F9 parses");
        set_binding(&mut overrides, ShortcutAction::ToggleFullscreen, Some(f9));
        assert_eq!(binding(&overrides, ShortcutAction::ToggleSidebar), None);

        let conflict = reset_action(&mut overrides, ShortcutAction::ToggleSidebar);
        assert_eq!(conflict, Some(ShortcutAction::ToggleFullscreen));
        assert_eq!(
            binding(&overrides, ShortcutAction::ToggleSidebar),
            Some(ShortcutAction::ToggleSidebar.default_combo())
        );
        assert_eq!(binding(&overrides, ShortcutAction::ToggleFullscreen), None);

        reset_all(&mut overrides);
        assert!(overrides.is_empty());
        for &action in ShortcutAction::ALL {
            assert_eq!(binding(&overrides, action), Some(action.default_combo()));
        }
    }

    #[test]
    fn app_prefs_serde_backward_compatible() {
        let prefs: AppPrefs = serde_json::from_str("{}").expect("empty object deserializes");
        assert!(prefs.shortcuts.is_empty());
        for &action in ShortcutAction::ALL {
            assert_eq!(
                binding(&prefs.shortcuts, action),
                Some(action.default_combo())
            );
        }
    }

    #[test]
    fn is_function_key_matches_f1_through_f24_only() {
        for key in ["F1", "F9", "F11", "F12", "F24"] {
            let combo = KeyCombo::parse(key).expect("function key parses");
            assert!(combo.is_function_key(), "{key} should be a function key");
        }
        let ctrl_f9 = KeyCombo::parse("Ctrl+F9").expect("Ctrl+F9 parses");
        assert!(ctrl_f9.is_function_key());

        for key in ["F0", "F25", "F01", "F", "f", "a", "Left", "Escape"] {
            let combo = KeyCombo::parse(key).expect("non-function key parses");
            assert!(
                !combo.is_function_key(),
                "{key} should not be a function key"
            );
        }
    }

    #[test]
    fn retranslate_all_default_and_scope() {
        let action = ShortcutAction::RetranslateAll;
        assert_eq!(action.default_str(), "Shift+r");
        assert_eq!(action.scope(), ShortcutScope::Reader);
        let combo = action.default_combo();
        assert_eq!(combo.to_canonical(), "Shift+r");
        assert_eq!(combo.display_label(), "Shift + R");
        assert_ne!(combo, ShortcutAction::RetranslatePage.default_combo());

        let overrides = ShortcutOverrides::new();
        assert_eq!(
            lookup(&overrides, &combo, ShortcutScope::Reader),
            Some(action)
        );
        assert_eq!(
            lookup(
                &overrides,
                &ShortcutAction::RetranslatePage.default_combo(),
                ShortcutScope::Reader
            ),
            Some(ShortcutAction::RetranslatePage)
        );
    }

    #[test]
    fn retranslate_failed_default_and_scope() {
        let action = ShortcutAction::RetranslateFailed;
        assert_eq!(action.default_str(), "Alt+r");
        assert_eq!(action.scope(), ShortcutScope::Reader);
        assert!(action.requires_overlay_plugin());
        let combo = action.default_combo();
        assert_eq!(combo.to_canonical(), "Alt+r");
        assert_eq!(combo.display_label(), "Alt + R");
        assert_ne!(combo, ShortcutAction::RetranslatePage.default_combo());
        assert_ne!(combo, ShortcutAction::RetranslateAll.default_combo());

        let overrides = ShortcutOverrides::new();
        assert_eq!(
            lookup(&overrides, &combo, ShortcutScope::Reader),
            Some(action)
        );
    }

    #[test]
    fn overlay_shortcuts_disabled_without_overlay_plugin() {
        let overrides = ShortcutOverrides::new();
        for action in [
            ShortcutAction::RetranslatePage,
            ShortcutAction::RetranslateAll,
            ShortcutAction::RetranslateFailed,
            ShortcutAction::ToggleOverlay,
        ] {
            assert!(action.requires_overlay_plugin());
            let combo = action.default_combo();
            assert_eq!(
                lookup_for_scope(&overrides, &combo, ShortcutScope::Reader, false),
                None
            );
            assert!(!is_claimed_with(&overrides, &combo, false));
            assert_eq!(
                lookup_for_scope(&overrides, &combo, ShortcutScope::Reader, true),
                Some(action)
            );
            assert!(is_claimed_with(&overrides, &combo, true));
        }

        // Regular reader shortcuts still work without overlay plugins.
        let next = ShortcutAction::NextPage.default_combo();
        assert_eq!(
            lookup_for_scope(&overrides, &next, ShortcutScope::Reader, false),
            Some(ShortcutAction::NextPage)
        );
    }
}
