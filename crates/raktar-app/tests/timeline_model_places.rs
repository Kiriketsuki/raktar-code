mod support;
use support::timeline_model::*;

#[test]
fn b25_b26_b27_b28_b29_e17_follow_transitions() {
    let state = FollowState::new();
    assert_eq!(state.mode(), FollowMode::Following);
    let state = state.apply(FollowEvent::NewContent);
    assert!(state.is_following());
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 200.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: false });
    assert!(state.shows_scroll_to_end());
    assert_eq!(
        state.apply(FollowEvent::NewContent).mode(),
        FollowMode::Released { at_end: false }
    );
    let state = state.apply(FollowEvent::JumpToEnd);
    assert!(state.is_following());
    let state = state.apply(FollowEvent::Left);
    assert_eq!(state.mode(), FollowMode::Released { at_end: true });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 10.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: true });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 100.0,
    });
    assert_eq!(state.mode(), FollowMode::Released { at_end: false });
    let state = state.apply(FollowEvent::PersonScrolled {
        distance_from_end: 5.0,
    });
    assert!(state.is_following());
}

#[test]
fn b25_a8_kept_place_holds_row_offset_open_rows_and_cap() {
    let mut model = TimelineModel::new();
    let _ = model.open_thread(Some("t1".to_string()));
    model.toggle_open_row("row-a");
    model.leave_thread("m5", Some(3), -12);
    let saved = model.kept_places().get("t1").expect("saved place");
    assert_eq!(saved.first_row, "m5");
    assert_eq!(saved.block_index, Some(3));
    assert_eq!(saved.offset, -12);
    assert!(saved.open_rows.contains("row-a"));
    assert!(saved.follow_was_on);
    let restored = model.open_thread(Some("t1".to_string())).expect("restored");
    assert_eq!(restored.first_row, "m5");
    assert_eq!(restored.block_index, Some(3));
    assert!(model.is_row_open("row-a"));
    assert!(model.follow().is_following());
    model.open_thread(Some("t2".to_string()));
    model.person_scrolled(200.0);
    model.toggle_open_row("row-b");
    model.leave_thread("m9", None, 4);
    model.open_thread(Some("t1".to_string()));
    let restored = model.open_thread(Some("t2".to_string())).expect("t2 place");
    assert!(!restored.follow_was_on);
    assert!(model.is_row_open("row-b"));
    assert!(model.follow().shows_scroll_to_end());
}

#[test]
fn b25_kept_places_keep_last_hundred_threads() {
    let mut places = KeptPlaces::new();
    for index in 0..KEPT_PLACE_LIMIT + 1 {
        let id = format!("t{index}");
        places.put(
            &id,
            KeptPlace {
                first_row: "m".to_string(),
                block_index: None,
                offset: 0,
                open_rows: BTreeSet::new(),
                open_folds: BTreeSet::new(),
                expanded_rows: BTreeSet::new(),
                follow_was_on: false,
                at_end: false,
            },
        );
    }
    assert_eq!(places.len(), KEPT_PLACE_LIMIT);
    assert!(places.get("t0").is_none());
    assert!(places.get("t1").is_some());
    assert!(places.take(&format!("t{}", KEPT_PLACE_LIMIT)).is_some());
}

#[test]
fn z2_open_thread_restores_expanded_folded_rows() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("u1", "user", 1, "completed", "long", "x", "x")],
    ));
    model.toggle_expanded("u1");
    assert!(model.is_expanded("u1"));
    model.leave_thread("default", None, 0);
    model.open_thread(Some("t2".to_string()));
    assert!(!model.is_expanded("u1"));
    model.open_thread(Some("t1".to_string()));
    assert!(model.is_expanded("u1"));
}

#[test]
fn b60_e19_a17_copy_uses_source_and_reports_a_refusal_with_a_notice() {
    let mut model = model_with(thread_data(
        1,
        vec![run("r1", "completed")],
        vec![message("u1", "user", 1, "completed", "typed", "x", "x")],
    ));
    let mut clipboard = FakeClipboard {
        copied: None,
        fail: None,
    };
    assert!(model.copy_row("u1", &mut clipboard, Duration::from_secs(1)));
    assert_eq!(clipboard.copied.as_deref(), Some("typed"));
    assert!(model.is_copied("u1", Duration::from_secs(1)));
    assert!(!model.is_copied("u1", Duration::from_secs(1) + COPY_FEEDBACK));
    assert!(!model.copy_row("missing", &mut clipboard, Duration::from_secs(2)));
    let mut failing = FakeClipboard {
        copied: None,
        fail: Some("refused".to_string()),
    };
    assert!(!model.copy_row("u1", &mut failing, Duration::from_secs(2)));
    assert_eq!(
        model.notice().map(|item| item.reason.as_str()),
        Some("refused")
    );
    model.dismiss_notice();
    assert!(model.notice().is_none());
}
