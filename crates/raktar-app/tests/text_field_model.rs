use raktar_app::text_field::text::{
    word_bounds_scan_steps, word_left_scan_steps, word_right_scan_steps,
};
use raktar_app::text_field::{
    FieldMode, KeyModifiers, MoveCommand, Platform, Position, TYPING_PAUSE_MS, TextConfig,
    TextModel, UNDO_LIMIT_BYTES, UNDO_LIMIT_ENTRIES, byte_to_utf16_offset, command_for_key,
    utf16_to_byte_offset,
};
use unicode_segmentation::UnicodeSegmentation;

fn boundary(line: &str, byte: usize) -> bool {
    if byte > line.len() || !line.is_char_boundary(byte) {
        return false;
    }
    byte == line.len() || line.grapheme_indices(true).any(|(start, _)| start == byte)
}

fn assert_valid(model: &TextModel) {
    let value = model.value();
    let lines: Vec<&str> = value.split('\n').collect();
    assert_eq!(lines.len(), model.line_count());
    let cursor = model.cursor();
    let line = lines.get(cursor.line).expect("cursor line");
    assert!(boundary(line, cursor.byte), "cursor {:?}", cursor);
    if let Some((start, end)) = model.selection() {
        let first = lines.get(start.line).expect("selection start line");
        let second = lines.get(end.line).expect("selection end line");
        assert!(boundary(first, start.byte), "selection start {:?}", start);
        assert!(boundary(second, end.byte), "selection end {:?}", end);
    }
}

struct Lcg(u64);

impl Lcg {
    fn step(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn random_edit(model: TextModel, action: u64, text: &str, now: u64) -> TextModel {
    match action {
        0 => model.type_text(text, now),
        1 => model.paste(text, now),
        2 => model.insert_line_break(now),
        3 => model.delete_backward(now),
        4 => model.delete_forward(now),
        5 => model.delete_word_backward(now),
        6 => model.compose_text(text, now).commit_composition(None, now),
        _ => model.compose_text(text, now).cancel_composition(),
    }
}

#[test]
fn r1_1_random_edits_keep_cursor_and_selection_on_grapheme_boundaries() {
    let mut random = Lcg(0x4200_2026);
    let mut model = TextModel::new(TextConfig::multi_line());
    let pieces = ["a", "é", "👨‍👩‍👧", "日", "e\u{301}", " ", "\n"];
    for step in 0..160u64 {
        let now = step * 50;
        let text = pieces[(random.step() as usize) % pieces.len()];
        model = match random.step() % 20 {
            0 => model.type_text(text, now),
            1 => model.paste(text, now),
            2 => model.insert_line_break(now),
            3 => model.delete_backward(now),
            4 => model.delete_forward(now),
            5 => model.delete_word_backward(now),
            6 => model.delete_word_forward(now),
            7 => model.move_left(random.step().is_multiple_of(2)),
            8 => model.move_right(random.step().is_multiple_of(2)),
            9 => model.move_word_left(random.step().is_multiple_of(2)),
            10 => model.move_word_right(random.step().is_multiple_of(2)),
            11 => model.move_up(random.step().is_multiple_of(2)),
            12 => model.move_down(random.step().is_multiple_of(2)),
            13 => model.move_home(random.step().is_multiple_of(2)),
            14 => model.move_end(random.step().is_multiple_of(2)),
            15 => model.move_doc_start(random.step().is_multiple_of(2)),
            16 => model.move_doc_end(random.step().is_multiple_of(2)),
            17 => model.undo(now),
            18 => model.redo(now),
            _ => model.compose_text(text, now),
        };
        if random.step().is_multiple_of(7) {
            model = if random.step().is_multiple_of(2) {
                model.commit_composition(None, now)
            } else {
                model.cancel_composition()
            };
        }
        assert_valid(&model);
    }
}

#[test]
fn r1_1_random_undo_and_redo_match_each_step_text() {
    let mut random = Lcg(0x4200_2027);
    let pieces = [
        "a",
        "e\u{301}",
        "\u{1F1FA}",
        "\u{1F1F8}",
        "\u{1F44D}",
        "\u{1F3FD}",
        "\u{1F469}",
        "\u{200D}",
        "\u{1F4BB}",
        "日",
        " ",
        "\n",
    ];
    let mut model = TextModel::new(TextConfig::multi_line());
    let mut history = vec![model.value()];
    for step in 0..60u64 {
        let now = step * (TYPING_PAUSE_MS + 1);
        let text = pieces[(random.step() as usize) % pieces.len()];
        let before = model.value();
        model = random_edit(model, random.step() % 8, text, now);
        assert_valid(&model);
        let after = model.value();
        if after != before {
            assert_eq!(model.undo_depth(), history.len());
            history.push(after);
        }
    }
    let mut undone = model;
    for expected in history.iter().rev().skip(1) {
        undone = undone.undo(1_000_000);
        assert_eq!(undone.value(), *expected);
        assert_valid(&undone);
    }
    assert_eq!(undone.value(), "");
    let mut redone = undone;
    for expected in history.iter().skip(1) {
        redone = redone.redo(1_000_000);
        assert_eq!(redone.value(), *expected);
        assert_valid(&redone);
    }
}

#[test]
fn r1_1_undo_and_redo_restore_joined_graphemes() {
    let combining = TextModel::new(TextConfig::single_line())
        .set_value("e", 0)
        .type_text("\u{301}", 1);
    assert_eq!(combining.clone().undo(2).value(), "e");
    assert_eq!(combining.clone().undo(2).redo(3).value(), "e\u{301}");
    let flag = TextModel::new(TextConfig::single_line())
        .set_value("\u{1F1FA}", 0)
        .type_text("\u{1F1F8}", 1);
    assert_eq!(flag.value(), "\u{1F1FA}\u{1F1F8}");
    assert_eq!(flag.clone().undo(2).value(), "\u{1F1FA}");
    assert_eq!(flag.clone().undo(2).redo(3).value(), "\u{1F1FA}\u{1F1F8}");
    let tone = TextModel::new(TextConfig::single_line())
        .set_value("\u{1F44D}", 0)
        .type_text("\u{1F3FD}", 1);
    assert_eq!(tone.clone().undo(2).value(), "\u{1F44D}");
    assert_eq!(tone.clone().undo(2).redo(3).value(), "\u{1F44D}\u{1F3FD}");
    let joiner = TextModel::new(TextConfig::single_line())
        .set_value("\u{1F469}", 0)
        .type_text("\u{200D}", 1);
    let joiner = joiner.type_text("\u{1F4BB}", 2_002);
    let once = joiner.clone().undo(3_000);
    assert_eq!(once.value(), "\u{1F469}\u{200D}");
    let twice = once.clone().undo(3_001);
    assert_eq!(twice.value(), "\u{1F469}");
    assert_eq!(
        twice.redo(3_002).redo(3_003).value(),
        "\u{1F469}\u{200D}\u{1F4BB}"
    );
}

#[test]
fn r1_1_composition_keeps_prefix_and_restores_without_snap() {
    let base = TextModel::new(TextConfig::single_line()).set_value("e", 0);
    let cancelled = base
        .clone()
        .compose_text("\u{301}", 1)
        .compose_text("\u{302}", 2)
        .cancel_composition();
    assert_eq!(cancelled.value(), "e");
    let changed = base
        .clone()
        .compose_text("\u{301}", 1)
        .compose_text("\u{302}", 2);
    assert_eq!(changed.value(), "e\u{302}");
    let committed = changed.commit_composition(None, 3);
    assert_eq!(committed.value(), "e\u{302}");
    assert_eq!(committed.undo(4).value(), "e");
    let replaced = base
        .clone()
        .compose_text("\u{301}", 1)
        .commit_composition(Some("\u{302}"), 2);
    assert_eq!(replaced.value(), "e\u{302}");
    assert_eq!(replaced.undo(3).value(), "e");
}

#[test]
fn r1_2_utf16_conversions_handle_two_unit_chars_joined_signs_and_mid_char() {
    let emoji = "😀";
    assert_eq!(byte_to_utf16_offset(emoji, 0), 0);
    assert_eq!(byte_to_utf16_offset(emoji, 1), 0);
    assert_eq!(byte_to_utf16_offset(emoji, 2), 0);
    assert_eq!(byte_to_utf16_offset(emoji, 3), 0);
    assert_eq!(byte_to_utf16_offset(emoji, 4), 2);
    assert_eq!(utf16_to_byte_offset(emoji, 0), 0);
    assert_eq!(utf16_to_byte_offset(emoji, 1), 0);
    assert_eq!(utf16_to_byte_offset(emoji, 2), 4);
    assert_eq!(utf16_to_byte_offset(emoji, 9), 4);
    let joined = "e\u{301}a";
    assert_eq!(byte_to_utf16_offset(joined, 1), 0);
    assert_eq!(byte_to_utf16_offset(joined, 3), 2);
    assert_eq!(utf16_to_byte_offset(joined, 1), 0);
    assert_eq!(utf16_to_byte_offset(joined, 2), 3);
    assert_eq!(utf16_to_byte_offset(joined, 3), 4);
}

#[test]
fn r1_2_model_utf16_positions_cover_lines_and_newlines() {
    let model = TextModel::new(TextConfig::multi_line()).set_value("😀e\u{301}\n日", 0);
    assert_eq!(model.utf16_len(), 6);
    assert_eq!(model.position_to_utf16(Position::new(0, 4)), 2);
    assert_eq!(model.position_to_utf16(Position::new(0, 7)), 4);
    assert_eq!(model.position_to_utf16(Position::new(1, 0)), 5);
    assert_eq!(model.position_to_utf16(Position::new(1, 3)), 6);
    assert_eq!(model.position_from_utf16(1), Position::new(0, 0));
    assert_eq!(model.position_from_utf16(2), Position::new(0, 4));
    assert_eq!(model.position_from_utf16(3), Position::new(0, 4));
    assert_eq!(model.position_from_utf16(4), Position::new(0, 7));
    assert_eq!(model.position_from_utf16(5), Position::new(1, 0));
    assert_eq!(model.position_from_utf16(6), Position::new(1, 3));
    assert_eq!(model.position_from_utf16(99), Position::new(1, 3));
}

#[test]
fn r1_3_moves_and_deletes_by_grapheme_word_line_and_both_ends() {
    let model = TextModel::new(TextConfig::multi_line()).set_value("one two three\nshort\nend", 0);
    let start = model.clone().move_doc_start(false).move_word_right(false);
    assert_eq!(start.cursor(), Position::new(0, 3));
    assert_eq!(
        start.clone().move_right(false).cursor(),
        Position::new(0, 4)
    );
    let selected = start.move_right(true);
    assert_eq!(
        selected.selection(),
        Some((Position::new(0, 3), Position::new(0, 4)))
    );
    assert_eq!(
        selected.clone().move_left(false).cursor(),
        Position::new(0, 3)
    );
    assert_eq!(selected.move_right(false).cursor(), Position::new(0, 4));
    let middle = model.select_to(Position::new(0, 7), false);
    assert_eq!(
        middle.clone().move_home(false).cursor(),
        Position::new(0, 0)
    );
    assert_eq!(
        middle.clone().move_end(false).cursor(),
        Position::new(0, 13)
    );
    assert_eq!(
        middle.clone().move_doc_start(false).cursor(),
        Position::new(0, 0)
    );
    assert_eq!(
        middle.clone().move_doc_end(false).cursor(),
        Position::new(2, 3)
    );
    assert_eq!(
        middle.move_home(true).selection(),
        Some((Position::new(0, 0), Position::new(0, 7)))
    );
}

#[test]
fn r1_3_vertical_move_keeps_column_over_short_line() {
    let model = TextModel::new(TextConfig::multi_line()).set_value("abcdef\nx\nabcdef", 0);
    let model = model.select_to(Position::new(0, 4), false);
    assert_eq!(model.cursor(), Position::new(0, 4));
    let down = model.move_down(false);
    assert_eq!(down.cursor(), Position::new(1, 1));
    let down_again = down.move_down(false);
    assert_eq!(down_again.cursor(), Position::new(2, 4));
    let up = down_again.move_up(false);
    assert_eq!(up.cursor(), Position::new(1, 1));
    assert_eq!(up.move_up(false).cursor(), Position::new(0, 4));
}

fn check_word_position(sample: &str, left: &[usize], right: &[usize], byte: usize) {
    let base = || TextModel::new(TextConfig::single_line()).set_value(sample, 0);
    let at = base()
        .move_doc_start(false)
        .select_to(Position::new(0, byte), false);
    assert_eq!(
        at.clone().move_word_left(false).cursor().byte,
        left[byte],
        "left {byte}"
    );
    assert_eq!(
        at.clone().move_word_right(false).cursor().byte,
        right[byte],
        "right {byte}"
    );
    if byte > 0 {
        let deleted = at.clone().delete_word_backward(1).value();
        assert_eq!(
            deleted,
            format!("{}{}", &sample[..left[byte]], &sample[byte..])
        );
    }
    if right[byte] > byte {
        let deleted = at.clone().delete_word_forward(1).value();
        assert_eq!(
            deleted,
            format!("{}{}", &sample[..byte], &sample[right[byte]..])
        );
    }
}

#[test]
fn r1_3_word_moves_and_deletes_work_at_every_position() {
    let sample = "foo bar-baz  qux!";
    let left = [
        0usize, 0, 0, 0, 0, 4, 4, 4, 4, 8, 8, 8, 8, 8, 13, 13, 13, 13,
    ];
    let right = [
        3usize, 3, 3, 7, 7, 7, 7, 11, 11, 11, 11, 16, 16, 16, 16, 16, 17, 17,
    ];
    let base = || TextModel::new(TextConfig::single_line()).set_value(sample, 0);
    for byte in 0..=sample.len() {
        check_word_position(sample, &left, &right, byte);
    }
    let mut forward = base().move_doc_start(false);
    for _ in 0..20 {
        let next = forward.clone().move_word_right(false);
        if next.cursor() == forward.cursor() {
            break;
        }
        forward = next;
    }
    assert_eq!(forward.cursor().byte, sample.len());
    let mut backward = base().move_doc_end(false);
    for _ in 0..20 {
        let next = backward.clone().move_word_left(false);
        if next.cursor() == backward.cursor() {
            break;
        }
        backward = next;
    }
    assert_eq!(backward.cursor().byte, 0);
}

#[test]
fn r1_4_word_scans_take_linear_steps_on_long_lines() {
    let words = "a".repeat(120_000);
    let spaces = " ".repeat(120_000);
    assert!(word_left_scan_steps(&words, words.len()) <= 120_002);
    assert!(word_right_scan_steps(&words, 0) <= 120_002);
    assert!(word_bounds_scan_steps(&words, 60_000) <= 240_004);
    assert!(word_left_scan_steps(&spaces, spaces.len()) <= 120_002);
    assert!(word_right_scan_steps(&spaces, 0) <= 120_002);
    assert!(word_bounds_scan_steps(&spaces, 60_000) <= 240_004);
    let model = TextModel::new(TextConfig::single_line()).set_value(&words, 0);
    assert_eq!(
        model
            .clone()
            .move_doc_end(false)
            .move_word_left(false)
            .cursor()
            .byte,
        0
    );
    assert_eq!(
        model
            .clone()
            .move_doc_start(false)
            .move_word_right(false)
            .cursor()
            .byte,
        words.len()
    );
    assert_eq!(
        model.select_word_at(Position::new(0, 60_000)).selection(),
        Some((Position::new(0, 0), Position::new(0, words.len())))
    );
}

fn platform_primary(platform: Platform) -> KeyModifiers {
    match platform {
        Platform::MacOs => KeyModifiers {
            platform: true,
            ..KeyModifiers::default()
        },
        Platform::Other => KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        },
    }
}

#[test]
fn r1_3_mac_and_other_system_keys_map_to_commands() {
    let mac = platform_primary(Platform::MacOs);
    let other = platform_primary(Platform::Other);
    let alt = KeyModifiers {
        alt: true,
        ..KeyModifiers::default()
    };
    assert_eq!(
        command_for_key("left", alt, Platform::MacOs),
        Some(MoveCommand::WordLeft)
    );
    assert_eq!(
        command_for_key("left", mac, Platform::MacOs),
        Some(MoveCommand::Home)
    );
    assert_eq!(
        command_for_key("backspace", alt, Platform::MacOs),
        Some(MoveCommand::WordBackspace)
    );
    assert_eq!(
        command_for_key("left", other, Platform::Other),
        Some(MoveCommand::WordLeft)
    );
    assert_eq!(
        command_for_key("home", KeyModifiers::default(), Platform::Other),
        Some(MoveCommand::Home)
    );
    assert_eq!(
        command_for_key("backspace", other, Platform::Other),
        Some(MoveCommand::WordBackspace)
    );
    assert_eq!(
        command_for_key("z", other, Platform::Other),
        Some(MoveCommand::Undo)
    );
    assert_eq!(
        command_for_key("z", KeyModifiers { shift: true, ..mac }, Platform::MacOs),
        Some(MoveCommand::Redo)
    );
    assert_eq!(
        command_for_key("y", other, Platform::Other),
        Some(MoveCommand::Redo)
    );
}

#[test]
fn r1_10_shortcuts_need_primary_alone() {
    for platform in [Platform::MacOs, Platform::Other] {
        let primary = platform_primary(platform);
        let alt = KeyModifiers {
            alt: true,
            ..primary
        };
        let shift = KeyModifiers {
            shift: true,
            ..primary
        };
        for (key, expected) in [
            ("a", MoveCommand::SelectAll),
            ("c", MoveCommand::Copy),
            ("x", MoveCommand::Cut),
            ("v", MoveCommand::Paste),
        ] {
            assert_eq!(command_for_key(key, primary, platform), Some(expected));
            assert_eq!(command_for_key(key, alt, platform), None);
            assert_eq!(command_for_key(key, shift, platform), None);
        }
    }
}

#[test]
fn r1_3_deletes_by_grapheme_word_line_and_ends() {
    let base =
        || TextModel::new(TextConfig::multi_line()).set_value("one two three\nshort\nend", 0);
    let at = |byte: usize| {
        base()
            .move_doc_start(false)
            .select_to(Position::new(0, byte), false)
    };
    assert_eq!(
        at(7).delete_backward(1).value(),
        "one two three\nshort\nend".replace("one two", "one tw")
    );
    assert_eq!(
        at(7).delete_word_backward(1).value(),
        "one  three\nshort\nend"
    );
    assert_eq!(
        at(4).delete_word_forward(1).value(),
        "one  three\nshort\nend"
    );
    assert_eq!(at(7).delete_forward(1).value(), "one twothree\nshort\nend");
    let line_start = base().select_to(Position::new(1, 0), false);
    assert_eq!(
        line_start.delete_backward(1).value(),
        "one two threeshort\nend"
    );
}

#[test]
fn r1_4_composition_start_change_end_is_one_undo_step() {
    let model = TextModel::new(TextConfig::single_line());
    let model = model.compose_text("に", 1);
    assert!(model.is_composing());
    assert_eq!(
        model.composition_range(),
        Some((Position::new(0, 0), Position::new(0, 3)))
    );
    let model = model.compose_text("にほ", 2);
    assert_eq!(model.value(), "にほ");
    let model = model.commit_composition(Some("日本"), 3);
    assert!(!model.is_composing());
    assert_eq!(model.value(), "日本");
    assert_eq!(model.undo_depth(), 1);
    assert_eq!(model.clone().undo(4).value(), "");
    assert_eq!(model.undo(4).redo_depth(), 1);
}

#[test]
fn r1_4_composition_cancel_and_owner_value_leave_clean_state() {
    let model = TextModel::new(TextConfig::single_line());
    let model = model.compose_text("あ", 1).compose_text("あい", 2);
    let cancelled = model.clone().cancel_composition();
    assert!(!cancelled.is_composing());
    assert_eq!(cancelled.value(), "");
    assert_eq!(cancelled.undo_depth(), 0);
    let replaced = model.clone().set_value("new", 3);
    assert!(!replaced.is_composing());
    assert_eq!(replaced.value(), "new");
    let restored = model.restore_value("back", 4);
    assert!(!restored.is_composing());
    assert_eq!(restored.value(), "back");
    assert!(restored.undo_depth() >= 1);
    // Spec 07 E13: a read-only path field keeps its start in view.
    let start = TextModel::new(TextConfig::single_line()).set_value_at_start("a long path", 0);
    assert_eq!(start.value(), "a long path");
    assert_eq!(start.cursor(), Position::new(0, 0));
    assert_eq!(start.selection(), None);
}

#[test]
fn r1_5_typing_joins_until_pause_move_paste_or_other_edit() {
    let mut model = TextModel::new(TextConfig::single_line())
        .type_text("a", 0)
        .type_text("b", 100);
    assert_eq!(model.undo_depth(), 1);
    model = model.paste("xy", 200);
    assert_eq!(model.undo_depth(), 2);
    model = model.move_left(false).type_text("c", 300);
    assert_eq!(model.undo_depth(), 3);
    let undo1 = model.clone().undo(400);
    assert_eq!(undo1.value(), "abxy");
    let undo2 = undo1.clone().undo(401);
    assert_eq!(undo2.value(), "ab");
    let undo3 = undo2.undo(402);
    assert_eq!(undo3.value(), "");
    assert_eq!(undo3.redo(403).value(), "ab");
    let paused = TextModel::new(TextConfig::single_line())
        .type_text("a", 0)
        .type_text("b", TYPING_PAUSE_MS + 1);
    assert_eq!(paused.undo_depth(), 2);
    let redo_cleared = paused.clone().undo(1).type_text("z", 2);
    assert_eq!(redo_cleared.redo_depth(), 0);
}

#[test]
fn r1_5_undo_history_limits_entries_and_bytes() {
    let mut model = TextModel::new(TextConfig::single_line());
    for step in 0..(UNDO_LIMIT_ENTRIES + 20) {
        model = model.paste("x", step as u64 + 1);
    }
    assert_eq!(model.undo_depth(), UNDO_LIMIT_ENTRIES);
    assert!(model.undo_bytes() <= UNDO_LIMIT_BYTES);
}

#[test]
fn r1_5_large_undo_entry_keeps_newest_and_earlier_steps() {
    let text = "word ".repeat(14_000);
    assert!(text.len() >= 70_000);
    let model = TextModel::new(TextConfig::single_line())
        .type_text("old", 0)
        .select_all()
        .paste(&text, 1)
        .select_all()
        .delete_backward(2);
    assert_eq!(model.value(), "");
    let undo_once = model.clone().undo(3);
    assert_eq!(undo_once.value(), text);
    let undo_twice = undo_once.undo(4);
    assert_eq!(undo_twice.value(), "old");
    const {
        assert!(UNDO_LIMIT_BYTES >= 4 * 120_000);
    }
    let message = "m".repeat(120_000);
    let pasted = TextModel::new(TextConfig::single_line()).paste(&message, 1);
    assert_eq!(pasted.undo(2).value(), "");
    let giant = "y".repeat(UNDO_LIMIT_BYTES + 100);
    let model = TextModel::new(TextConfig::single_line()).paste(&giant, 1);
    assert_eq!(model.undo_depth(), 1);
    assert!(model.undo_bytes() > UNDO_LIMIT_BYTES);
    assert_eq!(model.undo(2).value(), "");
}

#[test]
fn r1_5_owner_value_set_and_restore_follow_doc_comment() {
    let model = TextModel::new(TextConfig::single_line()).set_value("old", 0);
    let typed = model.type_text("x", 1);
    assert_eq!(typed.value(), "oldx");
    let set = typed.set_value("new", 2);
    assert_eq!(set.value(), "new");
    assert_eq!(set.cursor(), Position::new(0, 3));
    assert_eq!(set.undo_depth(), 0);
    assert_eq!(set.redo_depth(), 0);
    assert_eq!(set.clone().undo(3).value(), "new");
    let restored = set.type_text("!", 4).restore_value("back", 5);
    assert_eq!(restored.value(), "back");
    assert_eq!(restored.cursor(), Position::new(0, 4));
    assert_eq!(restored.undo_depth(), 2);
    let undo_restored = restored.clone().undo(6);
    assert_eq!(undo_restored.value(), "new!");
    assert_eq!(undo_restored.undo(7).value(), "new");
}

#[test]
fn r1_6_single_line_paste_turns_each_line_break_into_a_space() {
    let model = TextModel::new(TextConfig::single_line()).paste("a\nb\r\nc\rd", 1);
    assert_eq!(model.value(), "a b c d");
    assert_eq!(model.line_count(), 1);
    assert_eq!(model.cursor(), Position::new(0, 7));
    let multiline = TextModel::new(TextConfig::multi_line()).paste("a\r\nb\rc\n", 1);
    assert_eq!(multiline.value(), "a\nb\nc\n");
    assert_eq!(multiline.line_count(), 4);
    assert_eq!(multiline.cursor(), Position::new(3, 0));
}

#[test]
fn r1_9_model_edit_touches_one_line_in_long_text() {
    let text = "ab\n".repeat(59_999) + "ab";
    let model = TextModel::new(TextConfig::multi_line()).set_value(&text, 0);
    let before: Vec<u64> = (0..model.line_count())
        .map(|line| model.line_revision(line).unwrap_or(0))
        .collect();
    let edited = model
        .select_to(Position::new(30_000, 1), false)
        .type_text("x", 1);
    let touched = before
        .iter()
        .enumerate()
        .filter(|(line, revision)| edited.line_revision(*line) != Some(**revision))
        .count();
    assert_eq!(touched, 1);
    assert_eq!(edited.cursor(), Position::new(30_000, 2));
}

#[test]
fn r1_9_one_long_line_stays_one_line_after_edit() {
    let text = "a".repeat(120_000);
    let model = TextModel::new(TextConfig::single_line()).set_value(&text, 0);
    let edited = model.type_text("b", 1);
    assert_eq!(edited.line_count(), 1);
    assert_eq!(edited.value().len(), 120_001);
    assert_eq!(edited.cursor(), Position::new(0, 120_001));
}

#[test]
fn r1_11_disabled_and_read_only_models_block_every_edit() {
    let disabled = TextModel::new(TextConfig::single_line())
        .set_value("secret", 0)
        .with_mode(FieldMode::Disabled);
    let edited = disabled
        .type_text("x", 1)
        .paste("y", 2)
        .delete_backward(3)
        .delete_forward(4)
        .undo(5)
        .compose_text("z", 6)
        .commit_composition(None, 7)
        .cancel_composition();
    assert_eq!(edited.value(), "secret");
    assert_eq!(edited.undo_depth(), 0);
    assert!(!edited.is_composing());
    let read_only = TextModel::new(TextConfig::single_line())
        .set_value("secret", 0)
        .with_mode(FieldMode::ReadOnly);
    let edited = read_only
        .type_text("x", 1)
        .paste("y", 2)
        .delete_backward(3)
        .undo(4);
    assert_eq!(edited.value(), "secret");
    assert_eq!(edited.move_left(false).cursor(), Position::new(0, 5));
}

#[test]
fn r1_11_mode_change_ends_composition_and_blocks_later_edits() {
    let composing = TextModel::new(TextConfig::single_line()).compose_text("あ", 1);
    assert!(composing.is_composing());
    for mode in [FieldMode::Disabled, FieldMode::ReadOnly] {
        let model = composing.clone().with_mode(mode);
        assert!(!model.is_composing());
        assert_eq!(model.value(), "あ");
        assert_eq!(model.clone().commit_composition(Some("x"), 2).value(), "あ");
        assert_eq!(model.clone().paste("x", 2).value(), "あ");
        assert_eq!(model.clone().type_text("x", 2).value(), "あ");
        assert_eq!(model.clone().undo(2).value(), "あ");
    }
}

#[test]
fn r1_12_hidden_model_word_moves_do_not_reveal_words() {
    let model = TextModel::new(TextConfig::single_line().hidden()).type_text("secret word", 0);
    assert_eq!(model.cursor(), Position::new(0, 11));
    let moved = model.clone().move_word_left(false);
    assert_eq!(moved.cursor(), Position::new(0, 10));
    assert_eq!(model.select_word_at(Position::new(0, 0)).selection(), None);
    let normal = TextModel::new(TextConfig::single_line()).set_value("secret word", 0);
    assert_ne!(normal.move_word_left(false).cursor(), moved.cursor());
}

#[test]
fn r1_13_debug_output_contains_no_text_of_a_person() {
    let visible = TextModel::new(TextConfig::single_line()).set_value("private words", 0);
    let hidden = TextModel::new(TextConfig::single_line().hidden()).set_value("private words", 0);
    assert!(!format!("{visible:?}").contains("private"));
    assert!(!format!("{hidden:?}").contains("private"));
    assert_eq!(hidden.value(), "private words");
}
