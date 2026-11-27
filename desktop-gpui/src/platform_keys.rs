//! Platform-aware keybindings. Monitter's shortcuts are written for macOS with
//! `cmd`. On other platforms `cmd` is the Super key, which desktop environments
//! reserve, so plain `cmd-…` shortcuts use `ctrl` there instead.
//!
//! `cmd` combined with `ctrl` stays on Super+Ctrl: that is what Settings documents
//! for pane navigation, and swapping it would collide with the `cmd-alt-…` shortcuts.

use gpui_kit::{Action, KeyBinding};

/// Drop-in replacement for `KeyBinding::new` that translates the keystroke for the platform.
pub fn new<A: Action>(keystrokes: &str, action: A, context: Option<&str>) -> KeyBinding {
    KeyBinding::new(&translate(keystrokes), action, context)
}

/// Register the existing platform shortcut and its macOS-shaped Super alias on Linux.
pub fn with_super<A: Action + Clone>(keystrokes: &str, action: A, context: Option<&str>) -> Vec<KeyBinding> {
    bindings_for_platform(keystrokes, action, context, cfg!(all(target_os = "linux", not(test))))
}

fn bindings_for_platform<A: Action + Clone>(
    keystrokes: &str,
    action: A,
    context: Option<&str>,
    linux: bool,
) -> Vec<KeyBinding> {
    let mut bindings = Vec::new();
    if linux {
        if let Some(alias) = super_alias(keystrokes) {
            bindings.push(KeyBinding::new(&alias, action.clone(), context));
        }
        let translated = keystrokes.split(' ').map(to_ctrl).collect::<Vec<_>>().join(" ");
        bindings.push(KeyBinding::new(&translated, action, context));
    } else {
        bindings.push(new(keystrokes, action, context));
    }
    bindings
}

/// `cmd` already means Super in GPUI. `secondary` means Ctrl on Linux.
fn super_alias(keystrokes: &str) -> Option<String> {
    let mut changed = false;
    let alias = keystrokes.split(' ').map(|stroke| {
        let mut parts = stroke.split('-').collect::<Vec<_>>();
        // Do not inspect the final key, which can itself be punctuation.
        let end = parts.len().saturating_sub(1);
        let modifiers = &mut parts[..end];
        if modifiers.contains(&"cmd") && !modifiers.contains(&"ctrl") {
            changed = true;
        }
        for modifier in modifiers.iter_mut() {
            if *modifier == "secondary" {
                *modifier = "cmd";
                changed = true;
            }
        }
        parts.join("-")
    }).collect::<Vec<_>>().join(" ");
    changed.then_some(alias)
}

/// macOS keeps `cmd`. Tests keep it on every platform so they exercise the same bindings.
fn translate(keystrokes: &str) -> String {
    if cfg!(any(target_os = "macos", test)) {
        keystrokes.to_owned()
    } else {
        keystrokes.split(' ').map(to_ctrl).collect::<Vec<_>>().join(" ")
    }
}

/// Translate one keystroke such as `cmd-shift-t` to `ctrl-shift-t`. Only the modifier
/// prefix is inspected, so keys like `[`, `,` and `-` pass through untouched.
fn to_ctrl(keystroke: &str) -> String {
    const MODIFIERS: [&str; 6] = ["secondary", "ctrl", "alt", "shift", "cmd", "fn"];
    let mut rest = keystroke;
    let mut modifiers: Vec<&str> = Vec::new();
    while let Some((head, tail)) = rest.split_once('-') {
        if !MODIFIERS.contains(&head) || tail.is_empty() {
            break;
        }
        modifiers.push(head);
        rest = tail;
    }
    if modifiers.contains(&"cmd") && !modifiers.contains(&"ctrl") {
        for modifier in modifiers.iter_mut().filter(|modifier| **modifier == "cmd") {
            *modifier = "ctrl";
        }
    }
    modifiers.push(rest);
    modifiers.join("-")
}

#[cfg(test)]
mod tests {
    use super::{bindings_for_platform, super_alias, to_ctrl};
    use gpui_kit::{Keystroke, KeyBinding};
    use crate::native_navigation::OpenVerticalSplit;

    fn matches(binding: &KeyBinding, keys: &str) -> bool {
        let keys = keys.split_whitespace().map(|key| Keystroke::parse(key).unwrap()).collect::<Vec<_>>();
        binding.match_keystrokes(&keys) == Some(false)
    }

    #[test]
    fn linux_registers_super_and_ctrl_with_same_action_and_context() {
        let context = Some("MonitterNativeBrowser");
        let bindings = bindings_for_platform("cmd-shift-t", OpenVerticalSplit, context, true);
        assert_eq!(bindings.len(), 2);
        assert!(matches(&bindings[0], "cmd-shift-t"));
        assert!(matches(&bindings[1], "ctrl-shift-t"));
        assert!(!matches(&bindings[0], "ctrl-shift-t"));
        let expected = KeyBinding::new("cmd-shift-t", OpenVerticalSplit, context);
        for binding in &bindings {
            assert_eq!(binding.action().name(), expected.action().name());
            assert_eq!(format!("{:?}", binding.predicate()), format!("{:?}", expected.predicate()));
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn linux_secondary_split_and_ctrl_cmd_register_without_duplicates() {
        let split = bindings_for_platform("secondary-shift-d", OpenVerticalSplit, None, true);
        assert_eq!(split.len(), 2);
        assert!(matches(&split[0], "cmd-shift-d"));
        assert!(matches(&split[1], "ctrl-shift-d"));
        let chord = bindings_for_platform("cmd-ctrl-left", OpenVerticalSplit, None, true);
        assert_eq!(chord.len(), 1);
        assert!(matches(&chord[0], "cmd-ctrl-left"));
    }

    #[test]
    fn super_alias_preserves_mac_structure_without_duplicating_ctrl_cmd() {
        assert_eq!(super_alias("cmd-shift-t"), Some("cmd-shift-t".into()));
        assert_eq!(super_alias("secondary-shift-d"), Some("cmd-shift-d".into()));
        assert_eq!(super_alias("cmd--"), Some("cmd--".into()));
        assert_eq!(super_alias("cmd-ctrl-left"), None);
        assert_eq!(super_alias("ctrl-shift-k"), None);
    }

    #[test]
    fn plain_cmd_becomes_ctrl() {
        assert_eq!(to_ctrl("cmd-t"), "ctrl-t");
        assert_eq!(to_ctrl("cmd-shift-c"), "ctrl-shift-c");
        assert_eq!(to_ctrl("cmd-alt-left"), "ctrl-alt-left");
        assert_eq!(to_ctrl("alt-cmd-h"), "alt-ctrl-h");
        assert_eq!(to_ctrl("cmd-enter"), "ctrl-enter");
    }

    #[test]
    fn punctuation_keys_pass_through() {
        assert_eq!(to_ctrl("cmd-["), "ctrl-[");
        assert_eq!(to_ctrl("cmd-]"), "ctrl-]");
        assert_eq!(to_ctrl("cmd-,"), "ctrl-,");
        assert_eq!(to_ctrl("cmd--"), "ctrl--");
        assert_eq!(to_ctrl("cmd-1"), "ctrl-1");
    }

    #[test]
    fn cmd_with_ctrl_stays_on_super() {
        assert_eq!(to_ctrl("cmd-ctrl-left"), "cmd-ctrl-left");
        assert_eq!(to_ctrl("ctrl-cmd-f"), "ctrl-cmd-f");
    }

    #[test]
    fn bindings_without_cmd_are_unchanged() {
        assert_eq!(to_ctrl("ctrl-shift-k"), "ctrl-shift-k");
        assert_eq!(to_ctrl("alt-left"), "alt-left");
        assert_eq!(to_ctrl("ctrl-tab"), "ctrl-tab");
        assert_eq!(to_ctrl("escape"), "escape");
    }
}
