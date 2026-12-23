use raktar_app::open_parts::{EscapeOutcome, OpenParts};
#[test]
fn b48_escape_closes_the_top_part_only_and_is_consumed() {
    let parts = OpenParts::new().push("settings").push("menu");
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
    let parts = OpenParts::new().push("settings").push("menu");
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
