//! Pure rule tests for X11 held-key detection (no GPUI types, injectable clock).

use raktar_app::x11_held_key_rule::{SPLIT_REPEAT_MAX_MS, X11HeldKeyRule, canonical_key};

#[test]
fn initial_press_is_not_held_and_repeated_down_without_up_is_held() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("space", false, 0));
    assert!(rule.on_key_down("space", false, 660));
    assert!(rule.on_key_down("space", false, 700));
    rule.on_key_up("space", 1200);
    assert!(!rule.on_key_down("space", false, 1300));
}

#[test]
fn split_poll_within_limit_is_held_and_fast_separate_press_is_not() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("enter", false, 100));
    rule.on_key_up("enter", 760);
    assert!(rule.on_key_down("enter", false, 760));
    rule.on_key_up("enter", 800);
    assert!(rule.on_key_down("enter", false, 800 + SPLIT_REPEAT_MAX_MS));
    rule.on_key_up("enter", 900);
    assert!(!rule.on_key_down("enter", false, 900 + SPLIT_REPEAT_MAX_MS + 1));
}

#[test]
fn window_blur_clears_down_keys_and_recent_releases() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("space", false, 0));
    assert!(!rule.on_key_down("enter", false, 10));
    rule.on_key_up("enter", 20);
    rule.on_window_blur();
    assert!(!rule.on_key_down("space", false, 25));
    assert!(!rule.on_key_down("enter", false, 25));
}

#[test]
fn shift_changes_and_modifier_release_keep_same_key_identity() {
    assert_eq!(canonical_key("a"), "a");
    assert_eq!(canonical_key("A"), "a");
    assert_eq!(canonical_key("!"), "1");
    assert_eq!(canonical_key("?"), "/");
    assert_eq!(canonical_key(" "), "space");

    let mut rule = X11HeldKeyRule::new();
    // Hold 'a', press Shift while held -> 'A' repeats and releases.
    assert!(!rule.on_key_down("a", false, 0));
    assert!(rule.on_key_down("A", false, 660));
    rule.on_key_up("A", 800);
    assert!(!rule.on_key_down("a", false, 900));

    // Hold Shift+1 ('!'), release Shift before key -> '1' repeats and releases.
    assert!(!rule.on_key_down("!", false, 1000));
    assert!(rule.on_key_down("1", false, 1660));
    rule.on_key_up("1", 1800);
    assert!(!rule.on_key_down("1", false, 1900));
    rule.on_key_up("1", 1950);
    assert!(!rule.on_key_down("!", false, 2000));
}

#[test]
fn unrelated_keys_stay_independent_and_platform_mark_passes_through() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("space", false, 0));
    assert!(!rule.on_key_down("tab", false, 50));
    rule.on_key_up("tab", 60);
    assert!(rule.on_key_down("space", false, 700));
    assert!(rule.on_key_down("enter", true, 750));
}

#[test]
fn backward_timestamp_never_merges_with_future_release() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("space", false, 500));
    rule.on_key_up("space", 600);
    assert!(!rule.on_key_down("space", false, 100));
}
