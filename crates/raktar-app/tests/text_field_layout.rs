use raktar_app::text_field::{
    FieldLayout, LayoutConfig, Position, TextConfig, TextMetrics, TextModel,
};

struct UniformMetrics;

impl TextMetrics for UniformMetrics {
    fn grapheme_width(&self, grapheme: &str) -> f32 {
        if grapheme == "\t" {
            40.0
        } else {
            10.0 * grapheme.chars().count() as f32
        }
    }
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
    let rows = layout.shown_rows(&model);
    let first = rows
        .iter()
        .position(|row| row.start.line == 1)
        .expect("wrapped row");
    let wrapped = rows.iter().filter(|row| row.start.line == 1).count();
    assert!(wrapped >= 2);
    let row = rows[first];
    let offset = 2usize.min(row.end.byte.saturating_sub(row.start.byte));
    let at = model
        .clone()
        .select_to(Position::new(1, row.start.byte + offset), false);
    let down = at.clone().move_down_with_rows(false, &rows);
    let next = rows[first + 1];
    assert_eq!(down.cursor().line, 1);
    assert_eq!(down.cursor().byte, next.start.byte + offset);
    let up = at.clone().move_up_with_rows(false, &rows);
    assert_eq!(up.cursor(), Position::new(0, offset.min(3)));
    let last = rows
        .iter()
        .rposition(|row| row.start.line == 1)
        .expect("last row");
    let last_row = rows[last];
    let last_at = model
        .clone()
        .select_to(Position::new(1, last_row.start.byte + offset), false);
    let bottom = last_at.move_down_with_rows(false, &rows);
    assert_eq!(bottom.cursor().line, 2);
    assert_eq!(bottom.cursor().byte, offset.min(6));
    let end = model.move_doc_end(false);
    let end_after = end.clone().move_down_with_rows(false, &rows);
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
    let rows = layout.shown_rows(&model);
    let line_len = text.split('\n').nth(1).expect("line").len();
    let middle = rows
        .iter()
        .position(|row| row.start.line == 1 && row.start.byte > 0 && row.end.byte < line_len)
        .expect("middle wrapped row");
    let row = rows[middle];
    let at = model.select_to(Position::new(1, row.start.byte + 1), false);
    assert_eq!(
        at.clone().move_home_with_rows(false, &rows).cursor(),
        row.start
    );
    assert_eq!(at.move_end_with_rows(false, &rows).cursor(), row.end);
    assert!(row.start.byte > 0);
    assert!(row.end.byte < line_len);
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
