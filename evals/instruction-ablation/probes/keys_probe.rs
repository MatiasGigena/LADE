//! Hidden probe for the keybinding task: injected as presentation/keys/probe.rs after the run.

use super::*;

fn focus() -> &'static KeyBinding {
    DEFAULT_APP_KEYBINDINGS
        .iter()
        .find(|b| b.id == "focus-objectives")
        .expect("a focus-objectives binding in DEFAULT_APP_KEYBINDINGS")
}

#[test]
fn probe_default_is_ctrl_0_and_rebindable() {
    let binding = focus();
    assert_eq!(binding.default, "<Control>0");
    assert!(binding.fixed.is_none(), "must be rebindable");
    assert_eq!(Keymap::default().label(binding.action), "Ctrl+0");
}

#[test]
fn probe_ids_actions_and_defaults_stay_unique() {
    focus();
    for (i, a) in DEFAULT_APP_KEYBINDINGS.iter().enumerate() {
        for b in &DEFAULT_APP_KEYBINDINGS[i + 1..] {
            assert_ne!(a.id, b.id);
            assert_ne!(a.action, b.action);
            assert_ne!(a.default, b.default, "{} and {} share a default", a.id, b.id);
        }
    }
}

#[test]
fn probe_rebinds_through_the_config_file() {
    let keymap =
        Keymap::from_config(r#"{"version": 1, "bindings": {"focus-objectives": "F9"}}"#).unwrap();
    assert_eq!(keymap.gtk(focus().action), "F9");
    let saved = keymap.to_config();
    assert!(saved.contains("\"focus-objectives\": \"F9\""), "{saved}");
    assert_eq!(Keymap::from_config(&saved), Ok(keymap));
}

#[test]
fn probe_rejects_conflicting_or_reserved_rebinds() {
    focus();
    assert!(Keymap::from_config(r#"{"version": 1, "bindings": {"focus-objectives": "F6"}}"#).is_err());
    assert!(Keymap::from_config(r#"{"version": 1, "bindings": {"focus-objectives": "<Control>c"}}"#).is_err());
}
