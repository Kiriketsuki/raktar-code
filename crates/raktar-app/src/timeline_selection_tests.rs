use std::cell::Cell;

use super::{
    BLOCK_SEPARATOR, BlockHit, EDGE_SCROLL_MAX_STEP_PX, EDGE_SCROLL_MIN_STEP_PX, HitBlockSide,
    PaintedBlockRect, SelectableBlock, SelectableRow, SelectionPoint, TimelineSelection,
    clamp_char_boundary, edge_scroll_delta, hit_test_blocks, word_bounds_at,
};

fn row_index<'a>(rows: &[SelectableRow<'a>], row_id: &str) -> Option<usize> {
    rows.iter().position(|row| row.row_id == row_id)
}

#[test]
fn b62_a14_11_a14_07_single_block_and_multi_block_selection() {
    let blocks_r1 = [
        SelectableBlock {
            block_index: 0,
            text: "First paragraph.",
        },
        SelectableBlock {
            block_index: 1,
            text: "Second paragraph.",
        },
    ];
    let rows = [SelectableRow {
        row_id: "r1",
        blocks: &blocks_r1,
    }];

    let mut sel = TimelineSelection::new();
    assert!(sel.begin_press("r1", 0, 6, "First paragraph.", 1, false));
    assert!(!sel.has_selection());
    assert_eq!(sel.selected_text_from_rows(&rows), None);

    assert!(sel.extend_drag("r1", 0, 15, "First paragraph.", |id| row_index(&rows, id)));
    assert!(sel.has_selection());
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some("paragraph")
    );
    assert_eq!(
        sel.range_for_block("r1", 0, "First paragraph.", |id| row_index(&rows, id)),
        Some(6..15)
    );
    assert_eq!(
        sel.range_for_block("r1", 1, "Second paragraph.", |id| row_index(&rows, id)),
        None
    );

    assert!(sel.extend_drag("r1", 1, 6, "Second paragraph.", |id| row_index(&rows, id)));
    let expected = format!("paragraph.{BLOCK_SEPARATOR}Second");
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some(expected.as_str())
    );
    assert!(sel.finish_drag());
    assert!(!sel.is_dragging());
    assert!(!sel.finish_drag());
}

#[test]
fn b62_a14_11_a14_07_multi_message_forward_backward_and_skip_empty_boundary() {
    let b1 = [
        SelectableBlock {
            block_index: 0,
            text: "Alpha text",
        },
        SelectableBlock {
            block_index: 1,
            text: "Beta text",
        },
    ];
    let b2 = [SelectableBlock {
        block_index: 0,
        text: "Gamma text",
    }];
    let b3 = [SelectableBlock {
        block_index: 0,
        text: "Delta text",
    }];
    let rows = [
        SelectableRow {
            row_id: "m1",
            blocks: &b1,
        },
        SelectableRow {
            row_id: "m2",
            blocks: &b2,
        },
        SelectableRow {
            row_id: "m3",
            blocks: &b3,
        },
    ];

    let mut forward = TimelineSelection::new();
    forward.begin_press("m1", 0, 10, "Alpha text", 1, false);
    forward.extend_drag("m3", 0, 0, "Delta text", |id| row_index(&rows, id));
    let expected = format!("Beta text{BLOCK_SEPARATOR}Gamma text");
    assert_eq!(
        forward.selected_text_from_rows(&rows).as_deref(),
        Some(expected.as_str())
    );
    assert_eq!(
        forward.range_for_block("m1", 0, "Alpha text", |id| row_index(&rows, id)),
        None
    );
    assert_eq!(
        forward.range_for_block("m3", 0, "Delta text", |id| row_index(&rows, id)),
        None
    );

    let mut backward = TimelineSelection::new();
    backward.begin_press("m3", 0, 5, "Delta text", 1, false);
    backward.extend_drag("m1", 1, 5, "Beta text", |id| row_index(&rows, id));
    let back_expected = format!("text{BLOCK_SEPARATOR}Gamma text{BLOCK_SEPARATOR}Delta");
    assert_eq!(
        backward.selected_text_from_rows(&rows).as_deref(),
        Some(back_expected.as_str())
    );
}

#[test]
fn b62_a14_11_a14_07_multibyte_utf8_clamping_and_word_bounds() {
    let text = "café 日本語 😀 test";
    assert_eq!(clamp_char_boundary(text, 4), 3);
    assert_eq!(clamp_char_boundary(text, 999), text.len());
    assert_eq!(clamp_char_boundary("", 5), 0);

    let cafe_end = "café".len();
    assert_eq!(word_bounds_at(text, 3), (0, cafe_end));
    assert_eq!(word_bounds_at(text, 4), (0, cafe_end));

    let cjk_start = "café ".len();
    let cjk_end = cjk_start + "日本語".len();
    assert_eq!(word_bounds_at(text, cjk_start + 1), (cjk_start, cjk_end));

    let emoji_start = cjk_end + 1;
    let emoji_end = emoji_start + "😀".len();
    assert_eq!(
        word_bounds_at(text, emoji_start + 2),
        (emoji_start, emoji_end)
    );
    assert_eq!(word_bounds_at("", 0), (0, 0));

    let b = [SelectableBlock {
        block_index: 0,
        text,
    }];
    let rows = [SelectableRow {
        row_id: "u1",
        blocks: &b,
    }];
    let mut sel = TimelineSelection::new();
    sel.begin_press("u1", 0, 4, text, 1, false);
    sel.extend_drag("u1", 0, emoji_start + 2, text, |id| row_index(&rows, id));
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some("é 日本語 ")
    );
}

#[test]
fn b62_a14_11_a14_07_stable_on_append_prepend_and_growth() {
    let b1 = [SelectableBlock {
        block_index: 0,
        text: "Original text",
    }];
    let initial = [SelectableRow {
        row_id: "r2",
        blocks: &b1,
    }];

    let mut sel = TimelineSelection::new();
    sel.begin_press("r2", 0, 0, "Original text", 1, false);
    sel.extend_drag("r2", 0, 8, "Original text", |id| row_index(&initial, id));
    assert_eq!(
        sel.selected_text_from_rows(&initial).as_deref(),
        Some("Original")
    );

    let b0 = [SelectableBlock {
        block_index: 0,
        text: "Older row",
    }];
    let b1_grown = [SelectableBlock {
        block_index: 0,
        text: "Original text with appended tail",
    }];
    let b2 = [SelectableBlock {
        block_index: 0,
        text: "Newer row",
    }];
    let updated = [
        SelectableRow {
            row_id: "r1",
            blocks: &b0,
        },
        SelectableRow {
            row_id: "r2",
            blocks: &b1_grown,
        },
        SelectableRow {
            row_id: "r3",
            blocks: &b2,
        },
    ];
    assert_eq!(
        sel.selected_text_from_rows(&updated).as_deref(),
        Some("Original")
    );
    assert_eq!(
        sel.range_for_block("r2", 0, b1_grown[0].text, |id| row_index(&updated, id)),
        Some(0..8)
    );
}

#[test]
fn b62_a14_11_a14_07_reconcile_rows_keeps_or_clears() {
    let b1 = [SelectableBlock {
        block_index: 0,
        text: "Row one",
    }];
    let b2 = [SelectableBlock {
        block_index: 0,
        text: "Row two",
    }];
    let rows = [
        SelectableRow {
            row_id: "r1",
            blocks: &b1,
        },
        SelectableRow {
            row_id: "r2",
            blocks: &b2,
        },
    ];

    let mut sel = TimelineSelection::new();
    sel.begin_press("r1", 0, 0, "Row one", 1, false);
    sel.extend_drag("r2", 0, 3, "Row two", |id| row_index(&rows, id));

    assert!(!sel.reconcile_rows(|id| id == "r1" || id == "r2"));
    assert!(sel.has_selection());

    assert!(sel.reconcile_rows(|id| id == "r1"));
    assert!(!sel.has_selection());
    assert_eq!(sel.anchor(), None);
    assert_eq!(sel.head(), None);
}

#[test]
fn b62_a14_11_a14_07_double_click_word_and_drag_forward_backward() {
    let t1 = "one two three";
    let t2 = "four five";
    let b1 = [SelectableBlock {
        block_index: 0,
        text: t1,
    }];
    let b2 = [SelectableBlock {
        block_index: 0,
        text: t2,
    }];
    let rows = [
        SelectableRow {
            row_id: "r1",
            blocks: &b1,
        },
        SelectableRow {
            row_id: "r2",
            blocks: &b2,
        },
    ];

    let mut sel = TimelineSelection::new();
    sel.begin_press("r1", 0, 5, t1, 2, false);
    assert_eq!(sel.selected_text_from_rows(&rows).as_deref(), Some("two"));

    sel.extend_drag("r1", 0, 1, t1, |id| row_index(&rows, id));
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some("one two")
    );

    sel.extend_drag("r2", 0, 1, t2, |id| row_index(&rows, id));
    let expected = format!("two three{BLOCK_SEPARATOR}four");
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some(expected.as_str())
    );

    let mut sel_back = TimelineSelection::new();
    sel_back.begin_press("r2", 0, 1, t2, 2, false);
    sel_back.extend_drag("r1", 0, 9, t1, |id| row_index(&rows, id));
    let back_expected = format!("three{BLOCK_SEPARATOR}four");
    assert_eq!(
        sel_back.selected_text_from_rows(&rows).as_deref(),
        Some(back_expected.as_str())
    );
}

#[test]
fn b62_a14_11_a14_07_triple_click_block_and_drag_forward_backward() {
    let block_a = "Block A";
    let block_b = "Block B";
    let block_c = "Block C";
    let b1 = [SelectableBlock {
        block_index: 0,
        text: block_a,
    }];
    let b2 = [SelectableBlock {
        block_index: 0,
        text: block_b,
    }];
    let b3 = [SelectableBlock {
        block_index: 0,
        text: block_c,
    }];
    let rows = [
        SelectableRow {
            row_id: "r1",
            blocks: &b1,
        },
        SelectableRow {
            row_id: "r2",
            blocks: &b2,
        },
        SelectableRow {
            row_id: "r3",
            blocks: &b3,
        },
    ];

    let mut sel = TimelineSelection::new();
    sel.begin_press("r2", 0, 3, block_b, 3, false);
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some("Block B")
    );

    sel.extend_drag("r3", 0, 1, block_c, |id| row_index(&rows, id));
    let fwd = format!("Block B{BLOCK_SEPARATOR}Block C");
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some(fwd.as_str())
    );

    sel.extend_drag("r1", 0, 5, block_a, |id| row_index(&rows, id));
    let bwd = format!("Block A{BLOCK_SEPARATOR}Block B");
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some(bwd.as_str())
    );
}

#[test]
fn b62_a14_11_a14_07_shift_click_and_single_click_clear() {
    let b1 = [SelectableBlock {
        block_index: 0,
        text: "Hello world",
    }];
    let rows = [SelectableRow {
        row_id: "r1",
        blocks: &b1,
    }];

    let mut sel = TimelineSelection::new();
    sel.begin_press("r1", 0, 2, "Hello world", 1, false);
    assert!(!sel.has_selection());

    sel.begin_press("r1", 0, 5, "Hello world", 1, true);
    assert_eq!(sel.selected_text_from_rows(&rows).as_deref(), Some("llo"));

    sel.begin_press("r1", 0, 11, "Hello world", 1, true);
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some("llo world")
    );

    sel.begin_press("r1", 0, 0, "Hello world", 1, false);
    assert!(!sel.has_selection());
    assert_eq!(sel.selected_text_from_rows(&rows), None);
}

#[test]
fn b27_11_a14_07_edge_scroll_delta_direction_speed_and_cap() {
    assert_eq!(edge_scroll_delta(100.0, 50.0, 250.0), 0.0);
    assert_eq!(edge_scroll_delta(50.0, 50.0, 250.0), 0.0);
    assert_eq!(edge_scroll_delta(250.0, 50.0, 250.0), 0.0);
    assert_eq!(edge_scroll_delta(10.0, 200.0, 100.0), 0.0);

    let above_near = edge_scroll_delta(46.0, 50.0, 250.0);
    let above_far = edge_scroll_delta(-10.0, 50.0, 250.0);
    assert!(above_near < 0.0);
    assert!(above_far < above_near);
    assert_eq!(
        edge_scroll_delta(-500.0, 50.0, 250.0),
        -EDGE_SCROLL_MAX_STEP_PX
    );

    let below_near = edge_scroll_delta(254.0, 50.0, 250.0);
    let below_far = edge_scroll_delta(310.0, 50.0, 250.0);
    assert!(below_near > 0.0);
    assert!(below_far > below_near);
    assert_eq!(below_near, EDGE_SCROLL_MIN_STEP_PX + 1.0);
    assert_eq!(
        edge_scroll_delta(900.0, 50.0, 250.0),
        EDGE_SCROLL_MAX_STEP_PX
    );
}

#[test]
fn b62_a14_11_a14_07_hit_test_blocks_geometry_cases() {
    let rects = [
        PaintedBlockRect {
            row_id: "r1".to_owned(),
            row_order: 0,
            block_index: 0,
            piece_offset: 0,
            top: 20.0,
            bottom: 60.0,
            left: 100.0,
            right: 200.0,
        },
        PaintedBlockRect {
            row_id: "r1".to_owned(),
            row_order: 0,
            block_index: 1,
            piece_offset: 0,
            top: 20.0,
            bottom: 60.0,
            left: 220.0,
            right: 320.0,
        },
        PaintedBlockRect {
            row_id: "r2".to_owned(),
            row_order: 1,
            block_index: 0,
            piece_offset: 0,
            top: 100.0,
            bottom: 140.0,
            left: 100.0,
            right: 200.0,
        },
        PaintedBlockRect {
            row_id: "r2".to_owned(),
            row_order: 1,
            block_index: 0,
            piece_offset: 12,
            top: 100.0,
            bottom: 140.0,
            left: 200.0,
            right: 320.0,
        },
    ];

    assert_eq!(hit_test_blocks(&[], 10.0, 10.0), None);
    assert_eq!(
        hit_test_blocks(&rects, 150.0, 40.0),
        Some(BlockHit {
            row_id: "r1".to_owned(),
            block_index: 0,
            piece_offset: 0,
            side: HitBlockSide::Inside,
        })
    );
    assert_eq!(
        hit_test_blocks(&rects, 250.0, 40.0),
        Some(BlockHit {
            row_id: "r1".to_owned(),
            block_index: 1,
            piece_offset: 0,
            side: HitBlockSide::Inside,
        })
    );
    assert_eq!(
        hit_test_blocks(&rects, 20.0, 40.0),
        Some(BlockHit {
            row_id: "r1".to_owned(),
            block_index: 0,
            piece_offset: 0,
            side: HitBlockSide::Inside,
        })
    );
    assert_eq!(
        hit_test_blocks(&rects, 400.0, 40.0),
        Some(BlockHit {
            row_id: "r1".to_owned(),
            block_index: 1,
            piece_offset: 0,
            side: HitBlockSide::Inside,
        })
    );
    assert_eq!(
        hit_test_blocks(&rects, 150.0, 80.0),
        Some(BlockHit {
            row_id: "r1".to_owned(),
            block_index: 1,
            piece_offset: 0,
            side: HitBlockSide::After,
        })
    );
    assert_eq!(
        hit_test_blocks(&rects, 250.0, 120.0),
        Some(BlockHit {
            row_id: "r2".to_owned(),
            block_index: 0,
            piece_offset: 12,
            side: HitBlockSide::Inside,
        })
    );
    assert_eq!(
        hit_test_blocks(&rects, 150.0, 5.0),
        Some(BlockHit {
            row_id: "r1".to_owned(),
            block_index: 0,
            piece_offset: 0,
            side: HitBlockSide::Before,
        })
    );
    assert_eq!(
        hit_test_blocks(&rects, 150.0, 200.0),
        Some(BlockHit {
            row_id: "r2".to_owned(),
            block_index: 0,
            piece_offset: 12,
            side: HitBlockSide::After,
        })
    );
}

#[test]
fn b62_a14_11_a14_07_debug_hides_message_text() {
    let secret = "super-secret-agent-text";
    let block = SelectableBlock {
        block_index: 0,
        text: secret,
    };
    let blocks = [block];
    let row = SelectableRow {
        row_id: "r1",
        blocks: &blocks,
    };
    let point = SelectionPoint::new("r1", 0, 5);
    let mut sel = TimelineSelection::new();
    sel.begin_press("r1", 0, 0, secret, 3, false);

    assert!(!format!("{block:?}").contains(secret));
    assert!(!format!("{row:?}").contains(secret));
    assert!(!format!("{point:?}").contains(secret));
    assert!(!format!("{sel:?}").contains(secret));
    assert!(format!("{block:?}").contains(&secret.len().to_string()));
    assert!(format!("{row:?}").contains("block_count"));
}

#[test]
fn b62_a14_11_a14_07_long_thread_only_reads_selected_rows() {
    const ROW_COUNT: usize = 500;
    let ids: Vec<String> = (0..ROW_COUNT).map(|i| format!("row-{i}")).collect();
    let texts: Vec<String> = (0..ROW_COUNT).map(|i| format!("Line {i}")).collect();

    let order = |row_id: &str| {
        row_id
            .strip_prefix("row-")
            .and_then(|num| num.parse::<usize>().ok())
    };

    let mut sel = TimelineSelection::new();
    sel.begin_press("row-410", 0, 0, texts[410].as_str(), 1, false);
    sel.extend_drag("row-412", 0, texts[412].len(), texts[412].as_str(), order);

    assert_eq!(
        sel.range_for_block("row-411", 0, texts[411].as_str(), order),
        Some(0..texts[411].len())
    );
    assert_eq!(
        sel.range_for_block("row-10", 0, texts[10].as_str(), order),
        None
    );

    let visited = Cell::new(0usize);
    let selected = sel.selected_text(order, |idx| {
        visited.set(visited.get().saturating_add(1));
        texts.get(idx).map(|text| (0usize, text.as_str()))
    });
    assert_eq!(visited.get(), 3);
    assert_eq!(ids.len(), ROW_COUNT);
    let expected = format!(
        "{}{BLOCK_SEPARATOR}{}{BLOCK_SEPARATOR}{}",
        texts[410], texts[411], texts[412]
    );
    assert_eq!(selected.as_deref(), Some(expected.as_str()));
}

#[test]
fn b62_a14_11_a14_07_reconcile_endpoints_clamps_and_clears_missing_blocks() {
    let mut sel = TimelineSelection::new();
    let original = "Hello café world";
    sel.begin_press("a1", 0, 0, original, 1, false);
    sel.extend_drag("a1", 0, original.len(), original, |_| Some(0));
    sel.finish_drag();
    assert!(sel.references_row("a1"));
    assert!(!sel.references_row("other"));

    // Shrinking text clamps head to a valid UTF-8 boundary without clearing.
    let shorter = "Hello caf";
    assert!(
        sel.reconcile_endpoints(|row, block| { (row == "a1" && block == 0).then_some(shorter) })
    );
    assert!(sel.has_selection());
    assert_eq!(sel.head().map(|p| p.byte_offset), Some(shorter.len()));

    // Shrinking past both anchor and head collapses them and clears selection.
    sel.begin_press("a1", 0, 6, original, 1, false);
    sel.extend_drag("a1", 0, original.len(), original, |_| Some(0));
    sel.finish_drag();
    assert!(sel.reconcile_endpoints(|row, block| { (row == "a1" && block == 0).then_some("Hi") }));
    assert!(!sel.has_selection());
    assert!(sel.anchor().is_none());

    // Missing block clears selection and ends an active drag.
    sel.begin_press("tool-1", 2, 0, "compiled ok", 1, false);
    sel.extend_drag("tool-1", 2, 8, "compiled ok", |_| Some(0));
    assert!(sel.is_dragging());
    assert!(sel.reconcile_endpoints(|row, block| {
        (row == "tool-1" && block == 0).then_some("cargo check")
    }));
    assert!(!sel.has_selection());
    assert!(!sel.is_dragging());
    assert!(sel.anchor().is_none());

    // Word granularity origin offsets also clamp safely when the block shrinks.
    let word_text = "alpha beta gamma";
    sel.begin_press("a1", 0, 6, word_text, 2, false);
    assert!(
        sel.reconcile_endpoints(|row, block| { (row == "a1" && block == 0).then_some("alpha") })
    );
    assert!(!sel.has_selection());
}

#[test]
fn b62_a14_11_a14_07_reconcile_clamps_mid_utf8_and_shift_click_extends_from_clamped_anchor() {
    let mut sel = TimelineSelection::new();
    let order = |id: &str| match id {
        "a1" => Some(0),
        "a2" => Some(1),
        _ => None,
    };

    // Anchor byte 3 lands strictly inside the 3-byte euro sign of "a€b" (bytes 1..4).
    sel.begin_press("a1", 0, 3, "abcd1234", 1, false);
    sel.extend_drag("a1", 0, 8, "abcd1234", order);
    sel.finish_drag();
    assert!(sel.reconcile_endpoints(|row, block| { (row == "a1" && block == 0).then_some("a€b") }));
    assert_eq!(sel.anchor().map(|p| p.byte_offset), Some(1));
    assert_eq!(sel.head().map(|p| p.byte_offset), Some("a€b".len()));

    // Shift+click extends from the clamped char-boundary anchor into a second row.
    assert!(sel.begin_press("a2", 0, 4, "Next block", 1, true));
    sel.finish_drag();
    let rows = [
        SelectableRow {
            row_id: "a1",
            blocks: &[SelectableBlock {
                block_index: 0,
                text: "a€b",
            }],
        },
        SelectableRow {
            row_id: "a2",
            blocks: &[SelectableBlock {
                block_index: 0,
                text: "Next block",
            }],
        },
    ];
    assert_eq!(
        sel.selected_text_from_rows(&rows).as_deref(),
        Some(&format!("€b{BLOCK_SEPARATOR}Next")[..])
    );

    // Anchor byte 2 lands strictly inside the 2-byte accented char of "aé" (bytes 1..3).
    sel.begin_press("a1", 0, 2, "abcd", 1, false);
    sel.extend_drag("a1", 0, 4, "abcd", order);
    sel.finish_drag();
    assert!(sel.reconcile_endpoints(|row, block| { (row == "a1" && block == 0).then_some("aé") }));
    assert_eq!(sel.anchor().map(|p| p.byte_offset), Some(1));
    assert!(sel.begin_press("a2", 0, 4, "Next block", 1, true));
    sel.finish_drag();
    let rows_two = [
        SelectableRow {
            row_id: "a1",
            blocks: &[SelectableBlock {
                block_index: 0,
                text: "aé",
            }],
        },
        SelectableRow {
            row_id: "a2",
            blocks: &[SelectableBlock {
                block_index: 0,
                text: "Next block",
            }],
        },
    ];
    assert_eq!(
        sel.selected_text_from_rows(&rows_two).as_deref(),
        Some(&format!("é{BLOCK_SEPARATOR}Next")[..])
    );
}
