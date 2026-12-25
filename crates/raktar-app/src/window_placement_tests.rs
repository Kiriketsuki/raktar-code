use super::*;

fn display() -> Rect {
    Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }
}

fn placement(x: i32, y: i32, width: i32, height: i32, maximized: bool) -> Placement {
    Placement {
        x,
        y,
        width,
        height,
        maximized,
    }
}

fn rect(width: i32, height: i32) -> Rect {
    Rect {
        x: 0,
        y: 0,
        width,
        height,
    }
}

fn saved(
    x: Option<i32>,
    y: Option<i32>,
    width: i32,
    height: i32,
    maximized: bool,
) -> SavedPlacement {
    SavedPlacement {
        x,
        y,
        width,
        height,
        maximized,
    }
}

fn restore_mode(
    mode: PlacementMode,
    area: Option<Rect>,
    saved_record: Option<SavedPlacement>,
    displays: &[Rect],
) -> Placement {
    initial_placement_for_mode(mode, area, area, saved_record, displays)
}

fn first_start(area: Rect) -> Placement {
    initial_placement(Some(area), Some(display()), None, &[])
}

fn restore(saved: Option<Placement>, displays: &[Rect]) -> Placement {
    initial_placement(Some(display()), Some(display()), saved, displays)
}

#[test]
fn b6_a3_e1_default_and_minimum_sizes_match_the_spec() {
    let default = first_start(display());
    assert_eq!(
        (default.x, default.y, default.width, default.height),
        (410, 150, 1100, 780)
    );
    assert_eq!((WINDOW_MIN_WIDTH, WINDOW_MIN_HEIGHT), (400, 360));
    assert!(!default.maximized);
    assert_eq!(
        initial_placement(None, None, None, &[]),
        placement(0, 0, 1100, 780, false)
    );
}

#[test]
fn b7_save_waits_500_ms_and_a_new_change_restarts_the_delay() {
    let mut tracker = PlacementTracker::new(first_start(display()));
    let bounds = |x, width| Rect {
        x,
        y: 100,
        width,
        height: 700,
    };
    tracker.bounds_changed(bounds(10, 900), false, Duration::from_secs(1));
    assert!(tracker.has_pending_save());
    assert_eq!(tracker.take_due_record(Duration::from_millis(1499)), None);
    let due = tracker
        .take_due_record(Duration::from_millis(1500))
        .expect("due record");
    assert_eq!(due, placement(10, 100, 900, 700, false));
    tracker.mark_saved();
    assert!(!tracker.has_pending_save());
    assert_eq!(tracker.take_due_record(Duration::from_secs(10)), None);
    tracker.bounds_changed(bounds(20, 500), false, Duration::from_millis(100));
    tracker.bounds_changed(bounds(30, 600), true, Duration::from_millis(300));
    assert_eq!(tracker.take_due_record(Duration::from_millis(700)), None);
    assert_eq!(
        tracker.take_due_record(Duration::from_millis(800)),
        Some(placement(30, 100, 600, 700, true))
    );
}

#[test]
fn b7_e15_a20_flush_on_quit_and_close_use_the_latest_bounds() {
    let mut tracker = PlacementTracker::new(first_start(display()));
    tracker.bounds_changed(
        Rect {
            x: 50,
            y: 60,
            width: 700,
            height: 600,
        },
        false,
        Duration::from_millis(100),
    );
    assert_eq!(
        tracker.flush_on_quit(),
        Some(placement(50, 60, 700, 600, false))
    );
    tracker.mark_saved();
    assert_eq!(tracker.flush_on_quit(), None);
    let saved = tracker.close_record(
        Rect {
            x: 80,
            y: 90,
            width: 800,
            height: 650,
        },
        true,
    );
    assert_eq!(saved, placement(80, 90, 800, 650, true));
    assert_eq!(tracker.take_due_record(Duration::from_secs(5)), None);
}

#[test]
fn b8_a4_e1_restore_checks_display_fit_edge_allowance_and_maximized() {
    let displays = [
        display(),
        Rect {
            x: 1920,
            y: 0,
            width: 1280,
            height: 1024,
        },
    ];
    let inside = placement(1920 - 1, 0, 800, 600, false);
    assert_eq!(restore(Some(inside), &displays), inside);
    let outside = placement(1920 - 2, 0, 800, 600, false);
    assert_eq!(restore(Some(outside), &displays), first_start(display()));
    let maximized = placement(100, 120, 900, 700, true);
    let restored = restore(Some(maximized), &[display()]);
    assert!(restored.maximized);
    assert_eq!((restored.x, restored.y), (100, 120));
    assert_eq!((restored.width, restored.height), (900, 700));
    let default = first_start(display());
    assert_eq!(restore(None, &[display()]), default);
    assert_eq!(
        restore(Some(placement(5000, 5000, 800, 600, false)), &[display()]),
        default
    );
    assert_eq!(
        restore(Some(placement(0, 0, 399, 600, false)), &[display()]),
        default
    );
}

#[test]
fn b8_a4_restores_placement_on_a_display_left_of_the_primary_display() {
    let primary = display();
    let left_display = Rect {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1080,
    };
    let displays = [primary, left_display];
    let fits = placement(-1400, 100, 800, 600, false);
    assert_eq!(
        initial_placement(Some(primary), Some(primary), Some(fits), &displays),
        fits
    );
    let crosses_left_edge = placement(-1922, 100, 800, 600, false);
    assert_eq!(
        initial_placement(
            Some(primary),
            Some(primary),
            Some(crosses_left_edge),
            &displays
        ),
        first_start(primary)
    );
}

#[test]
fn e1_a_record_below_the_minimum_size_is_invalid() {
    assert!(!placement(0, 0, 399, 400, false).is_valid());
    assert!(!placement(0, 0, 500, 359, false).is_valid());
    assert!(placement(0, 0, 400, 360, false).is_valid());
}

#[test]
fn b6_a3_free_area_cuts_the_window_and_centers_it() {
    let cases = [
        (1366, 728, (133, 0, 1100, 728)),
        (1024, 728, (0, 0, 1024, 728)),
    ];
    for (width, height, expected) in cases {
        let area = Rect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let placed = first_start(area);
        assert_eq!((placed.x, placed.y, placed.width, placed.height), expected);
        assert!(placed.x.saturating_add(placed.width) <= area.right());
        assert!(placed.y.saturating_add(placed.height) <= area.bottom());
    }
}

#[test]
fn b6_a3_free_area_below_minimum_keeps_minimum_at_top_left() {
    let area = Rect {
        x: 10,
        y: 20,
        width: 320,
        height: 240,
    };
    assert_eq!(first_start(area), placement(10, 20, 400, 360, false));
}

#[test]
fn b6_e1_missing_or_zero_free_area_uses_whole_display() {
    let main = Rect {
        x: 0,
        y: 0,
        width: 1366,
        height: 768,
    };
    let expected = placement(133, 0, 1100, 768, false);
    assert_eq!(initial_placement(None, Some(main), None, &[]), expected);
    let zero = Rect {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };
    assert_eq!(
        initial_placement(Some(zero), Some(main), None, &[]),
        expected
    );
}

#[test]
fn b6_e1_negative_origin_free_area_centers_within_it() {
    let area = Rect {
        x: -1366,
        y: 0,
        width: 1366,
        height: 728,
    };
    assert_eq!(first_start(area), placement(-1233, 0, 1100, 728, false));
}

#[test]
fn b8_e1_saved_larger_display_placement_opens_like_first_start() {
    let small = Rect {
        x: 0,
        y: 0,
        width: 1366,
        height: 768,
    };
    let free = Rect {
        x: 0,
        y: 0,
        width: 1366,
        height: 728,
    };
    let saved = placement(0, 0, 1600, 1000, false);
    assert_eq!(
        initial_placement(Some(free), Some(small), Some(saved), &[small]),
        placement(133, 0, 1100, 728, false)
    );
}

#[test]
fn b76_a40_wayland_restores_size_and_maximized_ignoring_saved_position() {
    let laptop = rect(1280, 800);
    let with_position = saved(Some(90), Some(10), 1260, 790, false);
    assert_eq!(
        restore_mode(
            PlacementMode::PositionAndSize,
            Some(laptop),
            Some(with_position),
            &[laptop]
        ),
        placement(90, 10, 1100, 780, false)
    );
    assert_eq!(
        restore_mode(
            PlacementMode::SizeOnly,
            Some(laptop),
            Some(with_position),
            &[laptop]
        ),
        placement(0, 0, 1260, 790, false)
    );
    let maximized_size_only = saved(None, None, 1260, 790, true);
    assert_eq!(
        restore_mode(
            PlacementMode::SizeOnly,
            Some(laptop),
            Some(maximized_size_only),
            &[laptop]
        ),
        placement(0, 0, 1260, 790, true)
    );
}

#[test]
fn b76_a40_wayland_rejects_oversized_or_invalid_and_uses_first_display_when_primary_missing() {
    let laptop = rect(1280, 800);
    let oversized = saved(None, None, 1600, 1000, false);
    assert_eq!(
        restore_mode(PlacementMode::SizeOnly, None, Some(oversized), &[laptop]),
        placement(0, 0, 1100, 780, false)
    );
    let too_small = saved(None, None, 399, 600, true);
    assert_eq!(
        restore_mode(PlacementMode::SizeOnly, None, Some(too_small), &[laptop]),
        placement(0, 0, 1100, 780, false)
    );
    let small = rect(1024, 720);
    assert_eq!(
        restore_mode(PlacementMode::SizeOnly, None, None, &[small]),
        placement(0, 0, 1024, 720, false)
    );
}

#[test]
fn b76_stored_data_loads_frozen_v0_1_0_json_for_both_modes() {
    let frozen_v0_1_0 = r#"{"x":90,"y":10,"width":1260,"height":790,"maximized":false}"#;
    let loaded: SavedPlacement =
        serde_json::from_str(frozen_v0_1_0).expect("parse v0.1.0 placement");
    assert!(loaded.is_valid());
    assert_eq!(loaded, saved(Some(90), Some(10), 1260, 790, false));
    let (wide, laptop) = (display(), rect(1280, 800));
    assert_eq!(
        restore_mode(
            PlacementMode::PositionAndSize,
            Some(wide),
            Some(loaded),
            &[wide]
        ),
        placement(90, 10, 1260, 790, false)
    );
    assert_eq!(
        restore_mode(
            PlacementMode::SizeOnly,
            Some(laptop),
            Some(loaded),
            &[laptop]
        ),
        placement(0, 0, 1260, 790, false)
    );
}

#[test]
fn b76_stored_data_writes_size_only_on_wayland_and_rejects_broken_records() {
    let size_only =
        SavedPlacement::from_placement(placement(90, 10, 1260, 790, true), PlacementMode::SizeOnly);
    let serialized = serde_json::to_string(&size_only).expect("serialize size-only placement");
    assert!(!serialized.contains("\"x\"") && !serialized.contains("\"y\""));
    let round_tripped: SavedPlacement =
        serde_json::from_str(&serialized).expect("parse size-only placement");
    assert_eq!(round_tripped, size_only);
    assert!(round_tripped.is_valid());
    let only_x: SavedPlacement =
        serde_json::from_str(r#"{"x":90,"width":1260,"height":790,"maximized":false}"#)
            .expect("parse x-only placement");
    let only_y: SavedPlacement =
        serde_json::from_str(r#"{"y":10,"width":1260,"height":790,"maximized":false}"#)
            .expect("parse y-only placement");
    assert!(!only_x.is_valid() && !only_y.is_valid());
    let unknown = r#"{"x":90,"y":10,"width":1260,"height":790,"maximized":false,"extra":1}"#;
    assert!(serde_json::from_str::<SavedPlacement>(unknown).is_err());
    let wayland_tracker =
        PlacementTracker::new_with_mode(placement(10, 20, 900, 700, true), PlacementMode::SizeOnly);
    assert_eq!(wayland_tracker.mode(), PlacementMode::SizeOnly);
    assert_eq!(
        wayland_tracker.saved_record(placement(10, 20, 900, 700, true)),
        saved(None, None, 900, 700, true)
    );
    let default_tracker = PlacementTracker::new(placement(10, 20, 900, 700, false));
    assert_eq!(default_tracker.mode(), PlacementMode::PositionAndSize);
    assert_eq!(
        default_tracker.saved_record(placement(10, 20, 900, 700, false)),
        saved(Some(10), Some(20), 900, 700, false)
    );
}

#[test]
fn b76_wayland_saved_file_centers_saved_size_in_free_area_on_x11() {
    let screen = rect(1920, 1080);
    let free = Rect {
        x: 0,
        y: 32,
        width: 1920,
        height: 1000,
    };
    let from_wayland = saved(None, None, 1000, 700, false);
    let placed = initial_placement_for_mode(
        PlacementMode::PositionAndSize,
        Some(free),
        Some(screen),
        Some(from_wayland),
        &[screen],
    );
    assert_eq!(placed, placement(460, 182, 1000, 700, false));

    let maximized_wayland = saved(None, None, 1000, 700, true);
    let placed_max = initial_placement_for_mode(
        PlacementMode::PositionAndSize,
        Some(free),
        Some(screen),
        Some(maximized_wayland),
        &[screen],
    );
    assert_eq!(placed_max, placement(460, 182, 1000, 700, true));

    let too_large = saved(None, None, 2000, 700, false);
    let fallback = initial_placement_for_mode(
        PlacementMode::PositionAndSize,
        Some(free),
        Some(screen),
        Some(too_large),
        &[screen],
    );
    assert_eq!(fallback, placement(410, 142, 1100, 780, false));

    // A larger second display must not allow a size-only record to overflow the main free area.
    let small_main = rect(1280, 800);
    let small_free = rect(1280, 760);
    let big_second = Rect {
        x: 1280,
        y: 0,
        width: 2560,
        height: 1440,
    };
    let overflows_main = saved(None, None, 1800, 1000, false);
    let b6 = initial_placement_for_mode(
        PlacementMode::PositionAndSize,
        Some(small_free),
        Some(small_main),
        Some(overflows_main),
        &[small_main, big_second],
    );
    assert_eq!(b6, placement(90, 0, 1100, 760, false));
}

#[test]
fn b7_linux_maximize_with_three_bounds_events_before_state_keeps_settled_rect() {
    let normal = Rect {
        x: 36,
        y: 21,
        width: 1000,
        height: 700,
    };
    let wide_at_old_origin = Rect {
        x: 36,
        y: 21,
        width: 1280,
        height: 800,
    };
    let screen = rect(1280, 800);
    let mut tracker = PlacementTracker::new_with_mode(
        placement(normal.x, normal.y, normal.width, normal.height, false),
        PlacementMode::PositionAndSize,
    )
    .with_preserve_normal_bounds(true);
    // Three bounds events arrive before the WM sets the maximized state.
    tracker.bounds_changed(wide_at_old_origin, false, Duration::from_millis(2_000));
    tracker.bounds_changed(screen, false, Duration::from_millis(2_005));
    tracker.bounds_changed(screen, false, Duration::from_millis(2_010));
    assert_eq!(
        tracker.placement(),
        placement(36, 21, 1000, 700, false),
        "bounds events alone must not change the settled normal rectangle"
    );
    assert_eq!(
        tracker.take_due_record_live(
            Duration::from_millis(2_509),
            Some((screen, WindowBoundsKind::Maximized)),
        ),
        None
    );
    let settled = tracker
        .take_due_record_live(
            Duration::from_millis(2_510),
            Some((screen, WindowBoundsKind::Maximized)),
        )
        .expect("due after 500 ms");
    assert_eq!(settled, placement(36, 21, 1000, 700, true));
    tracker.mark_saved();
    let closed = tracker.close_record_live(
        screen,
        WindowBoundsKind::Maximized,
        Duration::from_millis(2_600),
    );
    assert_eq!(closed, placement(36, 21, 1000, 700, true));
}

#[test]
fn b7_linux_maximize_restore_maximize_close_keeps_normal_size() {
    let normal = Rect {
        x: 40,
        y: 50,
        width: 1000,
        height: 700,
    };
    let screen = rect(1280, 800);
    let mut tracker = PlacementTracker::new_with_mode(
        placement(normal.x, normal.y, normal.width, normal.height, false),
        PlacementMode::PositionAndSize,
    )
    .with_preserve_normal_bounds(true);

    tracker.bounds_changed(screen, false, Duration::from_millis(100));
    let max1 = tracker
        .take_due_record_live(
            Duration::from_millis(600),
            Some((screen, WindowBoundsKind::Maximized)),
        )
        .expect("max1 settled");
    assert_eq!(max1, placement(40, 50, 1000, 700, true));
    tracker.mark_saved();

    tracker.bounds_changed(normal, false, Duration::from_millis(1_000));
    let restored = tracker
        .take_due_record_live(
            Duration::from_millis(1_500),
            Some((normal, WindowBoundsKind::Normal)),
        )
        .expect("restored settled");
    assert_eq!(restored, placement(40, 50, 1000, 700, false));
    tracker.mark_saved();

    tracker.bounds_changed(screen, false, Duration::from_millis(2_000));
    tracker.bounds_changed(screen, true, Duration::from_millis(2_010));
    let closed = tracker.close_record_live(
        screen,
        WindowBoundsKind::Maximized,
        Duration::from_millis(2_020),
    );
    assert_eq!(closed, placement(40, 50, 1000, 700, true));
}

#[test]
fn b7_linux_real_resize_then_close_or_quit_within_500ms_saves_new_size() {
    let start = placement(40, 50, 1000, 700, false);
    let resized = Rect {
        x: 60,
        y: 70,
        width: 900,
        height: 620,
    };
    let mut close_tracker = PlacementTracker::new_with_mode(start, PlacementMode::PositionAndSize)
        .with_preserve_normal_bounds(true);
    close_tracker.bounds_changed(resized, false, Duration::from_millis(100));
    assert_eq!(
        close_tracker.take_due_record_live(
            Duration::from_millis(400),
            Some((resized, WindowBoundsKind::Normal)),
        ),
        None
    );
    let closed = close_tracker.close_record_live(
        resized,
        WindowBoundsKind::Normal,
        Duration::from_millis(450),
    );
    assert_eq!(closed, placement(60, 70, 900, 620, false));

    let mut quit_tracker = PlacementTracker::new_with_mode(start, PlacementMode::PositionAndSize)
        .with_preserve_normal_bounds(true);
    quit_tracker.bounds_changed(resized, false, Duration::from_millis(100));
    let flushed = quit_tracker
        .flush_on_quit_live(
            Some((resized, WindowBoundsKind::Normal)),
            Duration::from_millis(450),
        )
        .expect("pending quit flush");
    assert_eq!(flushed, placement(60, 70, 900, 620, false));
}

#[test]
fn b7_linux_start_maximized_then_restore_gives_old_size() {
    let screen = rect(1280, 800);
    let old_normal = Rect {
        x: 40,
        y: 50,
        width: 1000,
        height: 700,
    };
    let saved_max = saved(Some(40), Some(50), 1000, 700, true);
    let restored_start = initial_placement_for_mode(
        PlacementMode::PositionAndSize,
        Some(screen),
        Some(screen),
        Some(saved_max),
        &[screen],
    );
    assert_eq!(restored_start, placement(40, 50, 1000, 700, true));

    let mut tracker =
        PlacementTracker::new_with_mode(restored_start, PlacementMode::PositionAndSize)
            .with_preserve_normal_bounds(true);
    // Startup geometry events before the WM reports maximized must not replace the saved normal rect.
    tracker.bounds_changed(screen, false, Duration::from_millis(20));
    tracker.bounds_changed(screen, true, Duration::from_millis(40));
    let still_max = tracker
        .take_due_record_live(
            Duration::from_millis(540),
            Some((screen, WindowBoundsKind::Maximized)),
        )
        .expect("settled maximized");
    assert_eq!(still_max, placement(40, 50, 1000, 700, true));
    tracker.mark_saved();

    // Closing while still maximized preserves the old normal size for the next start.
    assert_eq!(
        tracker.close_record_live(
            screen,
            WindowBoundsKind::Maximized,
            Duration::from_millis(600)
        ),
        placement(40, 50, 1000, 700, true)
    );

    // Restoring back to normal reports the old size and clears maximized.
    tracker.bounds_changed(old_normal, false, Duration::from_millis(1_000));
    let after_restore = tracker
        .take_due_record_live(
            Duration::from_millis(1_500),
            Some((old_normal, WindowBoundsKind::Normal)),
        )
        .expect("restored normal");
    assert_eq!(after_restore, placement(40, 50, 1000, 700, false));
}

#[test]
fn b7_linux_fullscreen_or_hidden_keeps_settled_rectangle_and_state() {
    let normal = placement(40, 50, 1000, 700, false);
    let screen = rect(1280, 800);
    let mut tracker = PlacementTracker::new_with_mode(normal, PlacementMode::PositionAndSize)
        .with_preserve_normal_bounds(true);
    tracker.bounds_changed(screen, false, Duration::from_millis(100));
    let due = tracker
        .take_due_record_live(
            Duration::from_millis(600),
            Some((screen, WindowBoundsKind::Fullscreen)),
        )
        .expect("due fullscreen");
    assert_eq!(due, normal);
    let closed = tracker.close_record_live(
        screen,
        WindowBoundsKind::Fullscreen,
        Duration::from_millis(700),
    );
    assert_eq!(closed, normal);

    // A maximized window minimized (hidden) keeps both normal rectangle and maximized=true.
    let maximized = placement(40, 50, 1000, 700, true);
    let mut min_tracker =
        PlacementTracker::new_with_mode(maximized, PlacementMode::PositionAndSize)
            .with_preserve_normal_bounds(true);
    min_tracker.bounds_changed(screen, false, Duration::from_millis(100));
    assert_eq!(
        min_tracker.take_due_record_live(
            Duration::from_millis(600),
            Some((screen, WindowBoundsKind::Fullscreen)),
        ),
        Some(maximized)
    );
}

#[test]
fn b8_x11_pending_initial_maximize_guards_early_same_bounds_and_allows_restore() {
    let saved_max = placement(36, 21, 1000, 700, true);
    let normal = saved_max.rect();
    let screen = rect(1280, 800);

    // Early close or quit with unchanged bounds keeps maximized=true.
    let mut early = PlacementTracker::new_with_mode(saved_max, PlacementMode::PositionAndSize)
        .with_preserve_normal_bounds(true)
        .with_pending_initial_maximize(true);
    early.bounds_changed(normal, false, Duration::from_millis(10));
    assert_eq!(
        early.close_record_live(normal, WindowBoundsKind::Normal, Duration::from_millis(100)),
        saved_max
    );
    assert_eq!(
        early.flush_on_quit_live(
            Some((normal, WindowBoundsKind::Normal)),
            Duration::from_millis(100),
        ),
        Some(saved_max)
    );
    // Once WM reports maximized, restore clears maximized and keeps old size.
    early.bounds_changed(screen, true, Duration::from_millis(200));
    early.bounds_changed(normal, false, Duration::from_millis(250));
    assert_eq!(
        early.close_record_live(normal, WindowBoundsKind::Normal, Duration::from_millis(300)),
        placement(36, 21, 1000, 700, false)
    );
}

#[test]
fn b8_x11_pending_initial_maximize_allows_different_bounds_and_expires_on_first_delay() {
    let saved_max = placement(36, 21, 1000, 700, true);
    let normal = saved_max.rect();
    let resized = Rect {
        x: 80,
        y: 90,
        width: 860,
        height: 580,
    };

    // Different normal bounds are never held back, even before 500 ms on close or quit.
    let mut resized_close =
        PlacementTracker::new_with_mode(saved_max, PlacementMode::PositionAndSize)
            .with_preserve_normal_bounds(true)
            .with_pending_initial_maximize(true);
    assert_eq!(
        resized_close.close_record_live(
            resized,
            WindowBoundsKind::Normal,
            Duration::from_millis(100)
        ),
        placement(80, 90, 860, 580, false)
    );
    let mut resized_quit =
        PlacementTracker::new_with_mode(saved_max, PlacementMode::PositionAndSize)
            .with_preserve_normal_bounds(true)
            .with_pending_initial_maximize(true);
    resized_quit.bounds_changed(resized, false, Duration::from_millis(10));
    assert_eq!(
        resized_quit.flush_on_quit_live(
            Some((resized, WindowBoundsKind::Normal)),
            Duration::from_millis(100),
        ),
        Some(placement(80, 90, 860, 580, false))
    );

    // First delay ends pending_initial_maximize BEFORE settle_live.
    let mut first_delay =
        PlacementTracker::new_with_mode(saved_max, PlacementMode::PositionAndSize)
            .with_preserve_normal_bounds(true)
            .with_pending_initial_maximize(true);
    first_delay.bounds_changed(normal, false, Duration::from_millis(10));
    assert_eq!(
        first_delay.take_due_record_live(
            Duration::from_millis(510),
            Some((normal, WindowBoundsKind::Normal)),
        ),
        Some(placement(36, 21, 1000, 700, false))
    );

    // Startup deadline expires after 500 ms even when no bounds event ever arrived.
    let mut no_event = PlacementTracker::new_with_mode(saved_max, PlacementMode::PositionAndSize)
        .with_preserve_normal_bounds(true)
        .with_pending_initial_maximize(true);
    assert_eq!(
        no_event.close_record_live(normal, WindowBoundsKind::Normal, Duration::from_millis(600)),
        placement(36, 21, 1000, 700, false)
    );
}
