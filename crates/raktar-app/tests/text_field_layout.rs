use raktar_app::text_field::{
    FieldLayout, LayoutConfig, Position, ShownRow, TextConfig, TextMetrics, TextModel,
};

struct UniformMetrics;

impl TextMetrics for UniformMetrics {
    fn grapheme_width(&self, grapheme: &str) -> f32 {
        if grapheme == "😀" {
            20.0
        } else if grapheme == "\t" {
            40.0
        } else {
            10.0 * grapheme.chars().count() as f32
        }
    }
}

fn row_at(rows: &[ShownRow], cursor: Position) -> Option<ShownRow> {
    rows.iter()
        .find(|row| cursor >= row.start && cursor < row.end)
        .or_else(|| rows.iter().rfind(|row| cursor == row.end))
        .copied()
}

fn config(width: f32, min_height: f32, max_height: f32) -> LayoutConfig {
    LayoutConfig {
        width,
        line_height: 10.0,
        min_height,
        max_height,
        multiline: true,
        caret_width: 1.0,
    }
}

fn single_config(width: f32) -> LayoutConfig {
    LayoutConfig {
        width,
        line_height: 10.0,
        min_height: 10.0,
        max_height: 10.0,
        multiline: false,
        caret_width: 1.0,
    }
}

#[test]
fn r1_8_multiline_wraps_grows_and_scrolls_to_cursor() {
    let metrics = UniformMetrics;
    let mut layout = FieldLayout::new(config(50.0, 20.0, 40.0));
    let model = TextModel::new(TextConfig::multi_line())
        .set_value("hello world\none two three\nfour\nfive six seven", 0);
    layout.update(&model, config(50.0, 20.0, 40.0), &metrics);
    assert!(layout.total_visual_lines() > 4);
    assert_eq!(layout.height(), 40.0);
    assert!(layout.is_cursor_visible(&model));
    let rows = layout.visible_rows(&model);
    assert!(!rows.is_empty() && rows.len() <= 4);
    assert_ne!(layout.scroll_anchor(), (0, 0));
    layout.update(&model, config(500.0, 20.0, 40.0), &metrics);
    assert!(layout.is_cursor_visible(&model));
}

#[test]
fn r1_8_height_grows_with_text_up_to_owner_limit() {
    let metrics = UniformMetrics;
    let mut layout = FieldLayout::new(config(200.0, 20.0, 40.0));
    let model = TextModel::new(TextConfig::multi_line()).set_value("a", 0);
    layout.update(&model, config(200.0, 20.0, 40.0), &metrics);
    assert_eq!(layout.height(), 20.0);
    let model = model.set_value("a\nb\nc", 0);
    layout.update(&model, config(200.0, 20.0, 40.0), &metrics);
    assert_eq!(layout.height(), 30.0);
    let model = model.set_value("a\nb\nc\nd\ne\nf", 0);
    layout.update(&model, config(200.0, 20.0, 40.0), &metrics);
    assert_eq!(layout.height(), 40.0);
    let rows = layout.visible_rows(&model);
    assert!(rows.len() <= 4);
}

#[test]
fn r1_8_single_line_scrolls_sideways_to_cursor() {
    let metrics = UniformMetrics;
    let text = "x".repeat(100);
    let mut layout = FieldLayout::new(single_config(50.0));
    let model = TextModel::new(TextConfig::single_line()).set_value(&text, 0);
    layout.update(&model, single_config(50.0), &metrics);
    assert!(layout.scroll_x() > 0.0);
    assert!(layout.is_cursor_visible(&model));
    let model = model.select_to(Position::new(0, 0), false);
    layout.update(&model, single_config(50.0), &metrics);
    assert_eq!(layout.scroll_x(), 0.0);
    assert!(layout.is_cursor_visible(&model));
    layout.update(&model, single_config(2000.0), &metrics);
    assert_eq!(layout.scroll_x(), 0.0);
    // Spec 07 E13: the path field shows the start of the path.
    let model = TextModel::new(TextConfig::single_line()).set_value_at_start(&text, 0);
    layout.update(&model, single_config(50.0), &metrics);
    assert_eq!(layout.scroll_x(), 0.0);
    assert!(layout.is_cursor_visible(&model));
}

#[test]
fn r1_9_layout_returns_only_visible_lines_for_long_text() {
    let metrics = UniformMetrics;
    let text = "ab\n".repeat(59_999) + "ab";
    let model = TextModel::new(TextConfig::multi_line()).set_value(&text, 0);
    let mut layout = FieldLayout::new(config(1000.0, 20.0, 100.0));
    layout.update(&model, config(1000.0, 20.0, 100.0), &metrics);
    let rows = layout.visible_rows(&model);
    assert!(!rows.is_empty() && rows.len() <= 10);
    assert!(layout.is_cursor_visible(&model));
    let wrapped = TextModel::new(TextConfig::single_line()).set_value(&"a".repeat(120_000), 0);
    let mut wrapped_layout = FieldLayout::new(single_config(100.0));
    let single_height = LayoutConfig {
        max_height: 100.0,
        min_height: 20.0,
        multiline: true,
        ..single_config(100.0)
    };
    wrapped_layout.update(&wrapped, single_height, &metrics);
    assert!(wrapped_layout.total_visual_lines() > 100);
    assert!(wrapped_layout.visible_rows(&wrapped).len() <= 10);
    assert!(wrapped_layout.is_cursor_visible(&wrapped));
}

#[test]
fn r1_8_cursor_stays_visible_after_moves_and_width_changes() {
    let metrics = UniformMetrics;
    let text = (0..40)
        .map(|line| format!("line {line} has some words"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut layout = FieldLayout::new(config(80.0, 20.0, 60.0));
    let model = TextModel::new(TextConfig::multi_line()).set_value(&text, 0);
    layout.update(&model, config(80.0, 20.0, 60.0), &metrics);
    assert!(layout.is_cursor_visible(&model));
    let top = model.clone().move_doc_start(false);
    layout.update(&top, config(80.0, 20.0, 60.0), &metrics);
    assert_eq!(layout.scroll_anchor(), (0, 0));
    assert!(layout.is_cursor_visible(&top));
    let middle = model.clone().select_to(Position::new(20, 5), false);
    layout.update(&middle, config(80.0, 20.0, 60.0), &metrics);
    assert!(layout.is_cursor_visible(&middle));
    layout.update(&middle, config(300.0, 20.0, 60.0), &metrics);
    assert!(layout.is_cursor_visible(&middle));
    let end = model.clone().move_doc_end(false);
    layout.update(&end, config(80.0, 20.0, 60.0), &metrics);
    assert!(layout.is_cursor_visible(&end));
}

#[test]
fn r1_8_vertical_moves_step_over_shown_rows_and_keep_column() {
    let metrics = UniformMetrics;
    let config = LayoutConfig {
        width: 100.0,
        line_height: 10.0,
        min_height: 20.0,
        max_height: 100.0,
        multiline: true,
        caret_width: 1.0,
    };
    let text = "top\nwrapped paragraph here that wraps many times\nbottom";
    let model = TextModel::new(TextConfig::multi_line()).set_value(text, 0);
    let mut layout = FieldLayout::new(config);
    layout.update(&model, config, &metrics);
    let cursor = Position::new(1, 2);
    let rows = layout.rows_around(&model, cursor, 1);
    assert!(rows.len() <= 3);
    let row = row_at(&rows, cursor).expect("current row");
    let next = rows
        .iter()
        .find(|candidate| candidate.start.line == 1 && candidate.start.byte > row.start.byte)
        .expect("next row");
    let offset = cursor.byte.saturating_sub(row.start.byte);
    let at = model.clone().select_to(cursor, false);
    let down = at.clone().move_down_with_rows(false, &rows);
    assert_eq!(
        down.cursor(),
        Position::new(1, next.start.byte.saturating_add(offset))
    );
    let up = at.clone().move_up_with_rows(false, &rows);
    assert_eq!(up.cursor(), Position::new(0, offset.min(3)));
    let line_len = text.split('\n').nth(1).expect("line").len();
    let last_cursor = Position::new(1, line_len);
    let rows_last = layout.rows_around(&model, last_cursor, 1);
    let last = row_at(&rows_last, last_cursor).expect("last row");
    let inside = Position::new(1, last.start.byte.saturating_add(1));
    let rows_inside = layout.rows_around(&model, inside, 1);
    let bottom = model
        .clone()
        .select_to(inside, false)
        .move_down_with_rows(false, &rows_inside);
    assert_eq!(bottom.cursor(), Position::new(2, 1));
    let end = model.clone().move_doc_end(false);
    let rows_end = layout.rows_around(&model, end.cursor(), 1);
    let end_after = end.clone().move_down_with_rows(false, &rows_end);
    assert_eq!(end_after.cursor(), end.cursor());
}

#[test]
fn r1_8_home_and_end_move_on_shown_rows() {
    let metrics = UniformMetrics;
    let config = LayoutConfig {
        width: 100.0,
        line_height: 10.0,
        min_height: 20.0,
        max_height: 100.0,
        multiline: true,
        caret_width: 1.0,
    };
    let text = "top\nwrapped paragraph here that wraps many times\nbottom";
    let model = TextModel::new(TextConfig::multi_line()).set_value(text, 0);
    let mut layout = FieldLayout::new(config);
    layout.update(&model, config, &metrics);
    let cursor = Position::new(1, 15);
    let rows = layout.rows_around(&model, cursor, 1);
    let row = row_at(&rows, cursor).expect("row");
    let line_len = text.split('\n').nth(1).expect("line").len();
    assert!(row.start.byte > 0 && row.end.byte < line_len);
    let at = model.clone().select_to(cursor, false);
    assert_eq!(
        at.clone().move_home_with_rows(false, &rows).cursor(),
        row.start
    );
    let end = at.clone().move_end_with_rows(false, &rows);
    assert_eq!(end.cursor(), row.last_cursor);
    assert!(row.last_cursor < row.end);
    let rows_end = layout.rows_around(&model, end.cursor(), 1);
    let end_again = end.clone().move_end_with_rows(false, &rows_end);
    assert_eq!(end_again.cursor(), row.last_cursor);
    let home = end_again.move_home_with_rows(false, &rows_end);
    assert_eq!(home.cursor(), row.start);
    assert_eq!(home.cursor().line, 1);
}

fn check_end_home_on_wrap(text: &str, cursor_byte: usize) {
    let metrics = UniformMetrics;
    let config = LayoutConfig {
        width: 100.0,
        line_height: 10.0,
        min_height: 20.0,
        max_height: 100.0,
        multiline: true,
        caret_width: 1.0,
    };
    let model = TextModel::new(TextConfig::multi_line()).set_value(text, 0);
    let mut layout = FieldLayout::new(config);
    layout.update(&model, config, &metrics);
    let cursor = Position::new(0, cursor_byte);
    let rows = layout.rows_around(&model, cursor, 1);
    let row = row_at(&rows, cursor).expect("wrapped row");
    assert!(row.last_cursor < row.end);
    let at = model.clone().select_to(cursor, false);
    let end = at.move_end_with_rows(false, &rows);
    assert_eq!(end.cursor(), row.last_cursor);
    let rows_end = layout.rows_around(&model, end.cursor(), 1);
    let end_again = end.clone().move_end_with_rows(false, &rows_end);
    assert_eq!(end_again.cursor(), row.last_cursor);
    let home = end_again.move_home_with_rows(false, &rows_end);
    assert_eq!(home.cursor(), row.start);
}

#[test]
fn r1_8_end_and_home_stay_on_wrapped_rows() {
    check_end_home_on_wrap("abcdefghij x y\nend", 9);
    check_end_home_on_wrap("abcdefghijklmno\nend", 5);
    check_end_home_on_wrap("abcdefgh😀x\nend", 3);
}

#[test]
fn r1_8_down_and_up_clamp_to_short_wrapped_row() {
    let metrics = UniformMetrics;
    let config = LayoutConfig {
        width: 100.0,
        line_height: 10.0,
        min_height: 20.0,
        max_height: 100.0,
        multiline: true,
        caret_width: 1.0,
    };
    let text = "abcdefghij😀😀abcdzzq\nend";
    let model = TextModel::new(TextConfig::multi_line()).set_value(text, 0);
    let mut layout = FieldLayout::new(config);
    layout.update(&model, config, &metrics);
    let cursor = Position::new(0, 9);
    let rows = layout.rows_around(&model, cursor, 1);
    let current = row_at(&rows, cursor).expect("row0");
    let target = rows
        .iter()
        .find(|row| row.start.line == 0 && row.start.byte > current.start.byte)
        .expect("short row");
    let down = model
        .clone()
        .select_to(cursor, false)
        .move_down_with_rows(false, &rows);
    assert_eq!(down.cursor(), target.last_cursor);
    assert!(target.last_cursor < target.end);
    let rows_down = layout.rows_around(&model, down.cursor(), 1);
    let up = down.clone().move_up_with_rows(false, &rows_down);
    assert_eq!(up.cursor(), cursor);
    assert_eq!(down.cursor().line, 0);
}

#[test]
fn r1_9_rows_around_builds_only_three_rows() {
    let metrics = UniformMetrics;
    let config = LayoutConfig {
        width: 800.0,
        line_height: 10.0,
        min_height: 20.0,
        max_height: 100_000.0,
        multiline: true,
        caret_width: 1.0,
    };
    let long = "a".repeat(120_000);
    let model = TextModel::new(TextConfig::multi_line()).set_value(&long, 0);
    let mut layout = FieldLayout::new(config);
    layout.update(&model, config, &metrics);
    assert!(layout.total_visual_lines() >= 1_500);
    let rows = layout.rows_around(&model, Position::new(0, 60_000), 1);
    assert!(!rows.is_empty() && rows.len() <= 3);
    let many = (0..60_000).map(|_| "ab").collect::<Vec<_>>().join("\n");
    let model = TextModel::new(TextConfig::multi_line()).set_value(&many, 0);
    let mut layout = FieldLayout::new(config);
    layout.update(&model, config, &metrics);
    let rows = layout.rows_around(&model, Position::new(30_000, 1), 1);
    assert!(!rows.is_empty() && rows.len() <= 3);
}
#[test]
fn r1_6_scroll_rows_keeps_cursor_out_of_view_until_follow() {
    let metrics = UniformMetrics;
    let config = LayoutConfig {
        width: 200.0,
        line_height: 10.0,
        min_height: 20.0,
        max_height: 60.0,
        multiline: true,
        caret_width: 1.0,
    };
    let text = (0..30)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let model = TextModel::new(TextConfig::multi_line()).set_value(&text, 0);
    let mut layout = FieldLayout::new(config);
    layout.update(&model, config, &metrics);
    assert!(layout.is_cursor_visible(&model));
    assert!(layout.scroll_rows(-5));
    assert!(!layout.is_cursor_visible(&model));
    assert!(layout.scroll_rows(-100));
    assert!(!layout.scroll_rows(-100));
    layout.follow_cursor();
    layout.update(&model, config, &metrics);
    assert!(layout.is_cursor_visible(&model));
    let single = TextModel::new(TextConfig::single_line()).set_value(&"x".repeat(100), 0);
    let single_config = LayoutConfig {
        width: 50.0,
        line_height: 10.0,
        min_height: 10.0,
        max_height: 10.0,
        multiline: false,
        caret_width: 1.0,
    };
    let mut sideways = FieldLayout::new(single_config);
    sideways.update(&single, single_config, &metrics);
    let right = sideways.scroll_x();
    assert!(right > 0.0);
    assert!(sideways.scroll_x_by(-10.0));
    assert!(sideways.scroll_x() < right);
    sideways.follow_cursor();
    sideways.update(&single, single_config, &metrics);
    assert_eq!(sideways.scroll_x(), right);
}
