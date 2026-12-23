use raktar_app::text_field::{
    FieldLayout, LayoutConfig, Position, TextConfig, TextMetrics, TextModel,
};

struct UniformMetrics;

impl TextMetrics for UniformMetrics {
    fn grapheme_width(&self, grapheme: &str) -> f32 {
        if grapheme == "\t" {
            f32::NAN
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
    let wider = layout.update(&model, config(500.0, 20.0, 40.0), &metrics);
    let _ = wider;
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
    let text = vec!["ab"; 60_000].join("\n");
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
    let top = model.move_doc_start(false);
    layout.update(&top, config(80.0, 20.0, 60.0), &metrics);
    assert_eq!(layout.scroll_anchor(), (0, 0));
    assert!(layout.is_cursor_visible(&top));
    let middle = model.select_to(Position::new(20, 5), false);
    layout.update(&middle, config(80.0, 20.0, 60.0), &metrics);
    assert!(layout.is_cursor_visible(&middle));
    layout.update(&middle, config(300.0, 20.0, 60.0), &metrics);
    assert!(layout.is_cursor_visible(&middle));
    let end = model.move_doc_end(false);
    layout.update(&end, config(80.0, 20.0, 60.0), &metrics);
    assert!(layout.is_cursor_visible(&end));
}
