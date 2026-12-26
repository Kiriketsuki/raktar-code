//! Pure rule tests for X11 held-key detection (no GPUI types, injectable clock).

use raktar_app::x11_held_key_rule::{
    REPEAT_MAX_GAP_MS, SPLIT_REPEAT_MAX_MS, X11HeldKeyRule, canonical_key,
};

#[test]
fn initial_press_is_not_held_and_slow_repeats_at_660ms_stay_held() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("space", false, 0));
    assert!(rule.on_key_down("space", false, 660));
    assert!(rule.on_key_down("space", false, 1320));
    // Each repeat renews the timestamp, so repeats stay held past REPEAT_MAX_GAP_MS.
    assert!(rule.on_key_down("space", false, 1980));
    assert!(rule.on_key_down("space", false, 2640));
    rule.on_key_up("space", 2700);
    assert!(!rule.on_key_down("space", false, 2800));
}

#[test]
fn lost_key_up_heals_after_repeat_max_gap_ms() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("enter", false, 100));
    assert!(rule.on_key_down("enter", false, 100 + REPEAT_MAX_GAP_MS));
    // No KeyUp arrives. After REPEAT_MAX_GAP_MS + 1 ms, the entry is stale.
    let stale_at = 100 + REPEAT_MAX_GAP_MS + REPEAT_MAX_GAP_MS + 1;
    assert!(!rule.on_key_down("enter", false, stale_at));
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
fn dead_key_or_other_name_on_release_does_not_block_next_real_press() {
    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("dead_acute", false, 0));
    rule.on_key_up("e", 20);
    assert!(!rule.on_key_down("e", false, 50));
    rule.on_key_up("e", 80);
    assert!(!rule.on_key_down("dead_acute", false, REPEAT_MAX_GAP_MS + 1));
}

#[test]
fn case_and_space_aliases_keep_same_key_identity() {
    assert_eq!(canonical_key("a"), "a");
    assert_eq!(canonical_key("A"), "a");
    assert_eq!(canonical_key(" "), "space");
    assert_eq!(canonical_key("space"), "space");

    let mut rule = X11HeldKeyRule::new();
    assert!(!rule.on_key_down("a", false, 0));
    assert!(rule.on_key_down("A", false, 660));
    rule.on_key_up("A", 800);
    assert!(!rule.on_key_down("a", false, 900));

    assert!(!rule.on_key_down(" ", false, 1000));
    assert!(rule.on_key_down("space", false, 1660));
    rule.on_key_up(" ", 1800);
    assert!(!rule.on_key_down("space", false, 1900));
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
