use raktar_app::open_parts::{EscapeOutcome, OpenParts};

#[test]
fn b48_escape_closes_the_top_part_only_and_is_consumed() {
    let parts = OpenParts::new().open("settings").open("menu");
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::ClosedTop("menu".to_string()));
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::ClosedTop("settings".to_string()));
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::NotConsumed);
    assert!(parts.is_empty());
}

#[test]
fn b48_escape_repeat_after_a_close_does_not_close_or_pass_on() {
    let parts = OpenParts::new().open("settings").open("menu");
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::ClosedTop("menu".to_string()));
    let (parts, outcome) = parts.escape(true);
    assert_eq!(outcome, EscapeOutcome::Consumed);
    assert_eq!(parts.top(), Some("settings"));
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::ClosedTop("settings".to_string()));
    let (parts, outcome) = parts.escape(true);
    assert_eq!((outcome, parts.len()), (EscapeOutcome::Consumed, 0));
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::NotConsumed);
    let (_parts, outcome) = parts.escape(true);
    assert_eq!(outcome, EscapeOutcome::NotConsumed);
}

#[test]
fn b48_remove_takes_out_a_part_below_the_top() {
    let parts = OpenParts::new().open("dialog").open("menu");
    let parts = parts.remove("dialog");
    assert_eq!((parts.top(), parts.len()), (Some("menu"), 1));
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::ClosedTop("menu".to_string()));
    assert!(parts.is_empty());
    assert!(parts.escape_is_free(false));
}

#[test]
fn b48_busy_top_part_keeps_its_place_and_consumes_escape() {
    let parts = OpenParts::new().open("dialog").set_busy("dialog", true);
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::Consumed);
    assert_eq!(parts.top(), Some("dialog"));
    assert!(!parts.escape_is_free(false));
    let parts = parts.set_busy("dialog", false);
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::ClosedTop("dialog".to_string()));
    assert!(parts.is_empty());
    assert!(!parts.escape_is_free(true));
    let (parts, outcome) = parts.escape(false);
    assert_eq!(outcome, EscapeOutcome::NotConsumed);
    assert!(parts.escape_is_free(false));
}

#[test]
fn frame_overlays_stay_above_other_frame_overlays_and_below_non_overlays() {
    let parts = OpenParts::new()
        .open("settings-screen")
        .open("settings-search-query")
        .open("work-panel-overlay")
        .open("sidebar-overlay");
    let ids: Vec<&str> = parts.part_ids().collect();
    assert_eq!(
        ids,
        vec![
            "work-panel-overlay",
            "sidebar-overlay",
            "settings-screen",
            "settings-search-query",
        ]
    );
    assert!(!parts.has_part_above("settings-screen", &["settings-search-query"]));
    let (parts, first) = parts.escape(false);
    assert_eq!(
        first,
        EscapeOutcome::ClosedTop("settings-search-query".to_string())
    );
    let (parts, second) = parts.escape(false);
    assert_eq!(
        second,
        EscapeOutcome::ClosedTop("settings-screen".to_string())
    );
    let (parts, third) = parts.escape(false);
    assert_eq!(
        third,
        EscapeOutcome::ClosedTop("sidebar-overlay".to_string())
    );
    let (parts, fourth) = parts.escape(false);
    assert_eq!(
        fourth,
        EscapeOutcome::ClosedTop("work-panel-overlay".to_string())
    );
    assert!(parts.is_empty());
}

#[test]
fn frame_overlay_opened_on_resize_keeps_inner_menu_on_top() {
    let parts = OpenParts::new()
        .open("work-panel-menu")
        .open("work-panel-overlay");
    let ids: Vec<&str> = parts.part_ids().collect();
    assert_eq!(ids, vec!["work-panel-overlay", "work-panel-menu"]);
    let (parts, first) = parts.escape(false);
    assert_eq!(
        first,
        EscapeOutcome::ClosedTop("work-panel-menu".to_string())
    );
    assert_eq!(parts.top(), Some("work-panel-overlay"));
}
