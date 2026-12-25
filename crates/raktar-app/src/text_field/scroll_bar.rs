//! Scroll bar target and view wiring for multiline text fields.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{App, Context, Entity, FocusHandle, Subscription, Window};

use super::focus_state::{
    clear_non_composer_focus, clear_text_field_focus, set_composition_state,
    set_non_composer_focus, set_text_field_focus,
};
use super::layout::FieldLayout;
use super::view::{TextEvent, TextFieldView};
use crate::scroll_bar_model::{ScrollBarDrag, ScrollThumb, offset_for_track_press};
use crate::scroll_bar_view::{ScrollBarView, ScrollMetrics, ScrollSource, ScrollTarget};

pub const COMPOSER_SCROLL_BAR_ID: &str = "scroll-bar-composer";

pub(super) struct TextFieldScrollTarget {
    layout: Rc<RefCell<FieldLayout>>,
    // Store the dragged offset so the thumb tracks the pointer between rows.
    drag: RefCell<Option<(ScrollBarDrag, f32)>>,
}

impl TextFieldScrollTarget {
    pub(super) fn new(layout: Rc<RefCell<FieldLayout>>) -> Self {
        Self {
            layout,
            drag: RefCell::new(None),
        }
    }
}

fn safe_metrics(part_height: f32, content_height: f32, offset: f32) -> ScrollMetrics {
    if !part_height.is_finite() || !content_height.is_finite() || !offset.is_finite() {
        return ScrollMetrics {
            part_height: 0.0,
            content_height: 0.0,
            offset: 0.0,
        };
    }
    let part = part_height.max(0.0);
    let content = content_height.max(part);
    let max = (content - part).max(0.0);
    ScrollMetrics {
        part_height: part,
        content_height: content,
        offset: offset.clamp(0.0, max),
    }
}

impl ScrollTarget for TextFieldScrollTarget {
    fn metrics(&self) -> ScrollMetrics {
        let (part_height, content_height, offset) = self.layout.borrow().vertical_scroll_metrics();
        safe_metrics(part_height, content_height, offset)
    }

    fn start_thumb_grab(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<ScrollThumb> {
        let metrics = self.metrics();
        let drag = ScrollBarDrag::grab(
            metrics.part_height,
            metrics.content_height,
            metrics.offset,
            pointer_y,
        )?;
        *self.drag.borrow_mut() = Some((drag, metrics.offset));
        Some(drag.thumb_at(metrics.offset))
    }

    fn start_track_press(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<ScrollThumb> {
        let metrics = self.metrics();
        let offset =
            offset_for_track_press(metrics.part_height, metrics.content_height, pointer_y)?;
        let drag = ScrollBarDrag::after_track_press(
            metrics.part_height,
            metrics.content_height,
            offset,
            pointer_y,
        )?;
        let _ = self.layout.borrow_mut().set_vertical_scroll_offset(offset);
        *self.drag.borrow_mut() = Some((drag, offset));
        Some(drag.thumb_at(offset))
    }

    fn drag_move(
        &self,
        pointer_y: f32,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<ScrollThumb> {
        let drag = self.drag.borrow().map(|(drag, _)| drag)?;
        let next_offset = drag.offset_for_pointer(pointer_y);
        *self.drag.borrow_mut() = Some((drag, next_offset));
        let _ = self
            .layout
            .borrow_mut()
            .set_vertical_scroll_offset(next_offset);
        Some(drag.thumb_at(next_offset))
    }

    fn drag_thumb(&self) -> Option<ScrollThumb> {
        self.drag
            .borrow()
            .map(|(drag, offset)| drag.thumb_at(offset))
    }

    fn drag_part_height(&self) -> Option<f32> {
        self.drag.borrow().map(|(drag, _)| drag.part_height())
    }

    fn end_drag(&self, _window: Option<&mut Window>, _cx: Option<&mut App>) {
        *self.drag.borrow_mut() = None;
    }

    fn is_dragging(&self) -> bool {
        self.drag.borrow().is_some()
    }
}

pub(super) fn spawn_field_scroll_bar(
    multiline: bool,
    composer_mode: bool,
    layout: Rc<RefCell<FieldLayout>>,
    cx: &mut Context<TextFieldView>,
) -> Option<Entity<ScrollBarView>> {
    if !multiline {
        return None;
    }
    let id = if composer_mode {
        COMPOSER_SCROLL_BAR_ID.to_string()
    } else {
        format!("scroll-bar-text-field-{:x}", cx.entity_id().as_u64())
    };
    let source = ScrollSource::Custom(Rc::new(TextFieldScrollTarget::new(layout)));
    Some(ScrollBarView::spawn(source, id, cx.entity_id(), cx))
}

pub(super) fn notify_field_scroll_bar(
    bar: &Option<Entity<ScrollBarView>>,
    cx: &mut Context<TextFieldView>,
) {
    if let Some(bar) = bar {
        let app: &mut App = cx;
        app.notify(bar.entity_id());
    }
}

pub(super) fn cancel_field_scroll_bar(
    bar: &Option<Entity<ScrollBarView>>,
    cx: &mut Context<TextFieldView>,
) {
    if let Some(bar) = bar {
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
    }
}

pub(super) fn register_focus_subscriptions(
    focus_handle: &FocusHandle,
    non_composer: bool,
    window: &mut Window,
    cx: &mut Context<TextFieldView>,
) -> (Subscription, Subscription) {
    let focus_in_handle = focus_handle.clone();
    let focus_in = cx.on_focus_in(focus_handle, window, move |_view, _window, cx| {
        set_text_field_focus(cx, focus_in_handle.clone());
        if non_composer {
            set_non_composer_focus(cx, focus_in_handle.clone());
        }
        cx.emit(TextEvent::FocusIn);
    });
    let focus_out_handle = focus_handle.clone();
    let focus_out = cx.on_blur(focus_handle, window, move |view, window, cx| {
        clear_text_field_focus(cx, &focus_out_handle);
        if non_composer {
            clear_non_composer_focus(cx, &focus_out_handle);
        }
        set_composition_state(cx, &focus_out_handle, false);
        view.blur_commit(window, cx);
    });
    (focus_in, focus_out)
}

#[cfg(test)]
mod tests {
    use super::super::layout::{FieldLayout, LayoutConfig, TextMetrics};
    use super::super::model::{TextConfig, TextModel};
    use super::safe_metrics;
    use crate::scroll_bar_view::ScrollMetrics;

    const CHAR_WIDTH: f32 = 10.0;
    const LINE_HEIGHT: f32 = 20.0;
    const FIELD_WIDTH: f32 = 80.0;
    const MIN_HEIGHT: f32 = 40.0;
    const MAX_HEIGHT: f32 = 60.0;
    const CARET_WIDTH: f32 = 2.0;

    struct FixedMetrics;

    impl TextMetrics for FixedMetrics {
        fn grapheme_width(&self, _grapheme: &str) -> f32 {
            CHAR_WIDTH
        }
    }

    fn multiline_config() -> LayoutConfig {
        LayoutConfig {
            width: FIELD_WIDTH,
            line_height: LINE_HEIGHT,
            min_height: MIN_HEIGHT,
            max_height: MAX_HEIGHT,
            multiline: true,
            caret_width: CARET_WIDTH,
        }
    }

    fn build_layout(text: &str, config: LayoutConfig) -> (TextModel, FieldLayout) {
        let model = if config.multiline {
            TextModel::new(TextConfig::multi_line()).set_value(text, 0)
        } else {
            TextModel::new(TextConfig::single_line()).set_value(text, 0)
        };
        let mut layout = FieldLayout::new(config);
        layout.update(&model, config, &FixedMetrics);
        (model, layout)
    }

    #[test]
    fn metrics_hide_bar_when_content_fits() {
        let (_, layout) = build_layout("one\ntwo\nthree", multiline_config());
        let (part, content, offset) = layout.vertical_scroll_metrics();
        assert_eq!(part, MAX_HEIGHT);
        assert_eq!(content, MAX_HEIGHT);
        assert_eq!(offset, 0.0);
    }

    #[test]
    fn metrics_show_bar_when_content_exceeds_max_height() {
        let (_, layout) = build_layout("1\n2\n3\n4\n5\n6", multiline_config());
        let (part, content, offset) = layout.vertical_scroll_metrics();
        let expected_max = 3.0 * LINE_HEIGHT;
        assert_eq!(part, MAX_HEIGHT);
        assert_eq!(content, MAX_HEIGHT + expected_max);
        assert_eq!(offset, expected_max);
    }

    #[test]
    fn set_offset_scrolls_to_top_middle_and_bottom() {
        let (_, mut layout) = build_layout("1\n2\n3\n4\n5\n6\n7", multiline_config());
        let max_offset = 4.0 * LINE_HEIGHT;

        assert!(layout.set_vertical_scroll_offset(-LINE_HEIGHT));
        assert_eq!(layout.scroll_anchor(), (0, 0));
        assert_eq!(layout.vertical_scroll_metrics().2, 0.0);

        assert!(layout.set_vertical_scroll_offset(2.0 * LINE_HEIGHT));
        assert_eq!(layout.scroll_anchor(), (2, 0));
        assert_eq!(layout.vertical_scroll_metrics().2, 2.0 * LINE_HEIGHT);

        assert!(layout.set_vertical_scroll_offset(max_offset + LINE_HEIGHT));
        assert_eq!(layout.scroll_anchor(), (4, 0));
        assert_eq!(layout.vertical_scroll_metrics().2, max_offset);
        assert!(!layout.set_vertical_scroll_offset(max_offset));
    }

    #[test]
    fn single_line_and_bad_values_are_safe() {
        let single = LayoutConfig {
            multiline: false,
            ..multiline_config()
        };
        let (_, mut layout) = build_layout("short text", single);
        assert_eq!(layout.vertical_scroll_metrics(), (0.0, 0.0, 0.0));
        assert!(!layout.set_vertical_scroll_offset(LINE_HEIGHT));

        let (_, mut fitting) = build_layout("one\ntwo", multiline_config());
        assert!(!fitting.set_vertical_scroll_offset(LINE_HEIGHT));
        assert!(!fitting.set_vertical_scroll_offset(f32::NAN));
        assert!(!fitting.set_vertical_scroll_offset(f32::INFINITY));

        assert_eq!(
            safe_metrics(f32::NAN, MAX_HEIGHT, 0.0),
            ScrollMetrics {
                part_height: 0.0,
                content_height: 0.0,
                offset: 0.0,
            }
        );
    }

    #[test]
    fn overflow_does_not_change_text_wrap_breaks() {
        let short = "alpha beta gamma";
        let overflow = "alpha beta gamma\none\ntwo\nthree\nfour";
        let config = multiline_config();
        let (short_model, short_layout) = build_layout(short, config);
        let (long_model, mut long_layout) = build_layout(overflow, config);

        assert!(long_layout.vertical_scroll_metrics().1 > MAX_HEIGHT);
        assert!(long_layout.set_vertical_scroll_offset(0.0));

        let short_rows = short_layout.visible_rows(&short_model);
        let long_rows = long_layout.visible_rows(&long_model);
        let short_first: Vec<_> = short_rows.iter().filter(|row| row.line == 0).collect();
        let long_first: Vec<_> = long_rows.iter().filter(|row| row.line == 0).collect();
        assert_eq!(short_first, long_first);
    }
}
