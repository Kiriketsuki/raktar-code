mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, Entity, FocusHandle, Pixels, Point, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
use raktar_app::text_field::{Position, TextConfig, TextFieldProps, TextFieldView, TextModel};

struct Harness {
    field: Option<Entity<TextFieldView>>,
    other: FocusHandle,
    parent_scrolls: Rc<Cell<usize>>,
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("scroll-root")
            .size_full()
            .relative()
            .on_scroll(cx.listener(|this, _event: &ScrollEvent, _window, _cx| {
                this.parent_scrolls
                    .set(this.parent_scrolls.get().saturating_add(1));
            }));
        if let Some(field) = self.field.clone() {
            root = root.child(field);
        }
        root.child(div().id("other").track_focus(&self.other))
    }
}

struct Fixture {
    field: Entity<TextFieldView>,
    parent_scrolls: Rc<Cell<usize>>,
}

fn setup(
    cx: &mut TestAppContext,
    model: TextModel,
    props: TextFieldProps,
) -> (Fixture, &mut VisualTestContext) {
    let parts = support::open_parts(cx);
    let other = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let other_root = other.clone();
    let parent_scrolls = Rc::new(Cell::new(0));
    let parent_scrolls_root = Rc::clone(&parent_scrolls);
    let (root, window) = cx.add_window_view(move |_window, _cx| Harness {
        field: None,
        other: other_root,
        parent_scrolls: parent_scrolls_root,
    });
    let field = window
        .new_window_entity(move |window, cx| TextFieldView::new(window, cx, parts, model, props));
    let field_root = field.clone();
    root.update_in(window, |harness, _window, _cx| {
        harness.field = Some(field_root);
    });
    support::activate(window);
    field.update_in(window, |view, window, cx| view.focus(window, cx));
    support::draw(window);
    (
        Fixture {
            field,
            parent_scrolls,
        },
        window,
    )
}

fn cursor(field: &Entity<TextFieldView>, cx: &VisualTestContext) -> Position {
    field.read_with(cx, |view, _| view.cursor())
}

fn wheel(cx: &mut VisualTestContext, position: Point<Pixels>, y: f32) {
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, y)),
        ..Default::default()
    });
    support::draw(cx);
}

fn wheel_pixels(cx: &mut VisualTestContext, position: Point<Pixels>, y: f32) {
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.0), px(y))),
        ..Default::default()
    });
    support::draw(cx);
}

#[gpui::test]
fn r1_6_mouse_wheel_scrolls_without_cursor_and_passes_ends(cx: &mut TestAppContext) {
    let text = (0..30)
        .map(|line| format!("line {line} has words"))
        .collect::<Vec<_>>()
        .join("\n");
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::multi_line()).set_value(&text, 0),
        TextFieldProps::new("Wheel").max_height(120.0),
    );
    let cursor_before = cursor(&fixture.field, cx);
    assert!(fixture.field.read_with(cx, |view, _| view.cursor_visible()));
    let bounds = cx.debug_bounds("text-field").expect("field bounds");
    let inside = point(bounds.left() + px(20.0), bounds.top() + px(12.0));
    wheel(cx, inside, 8.0);
    assert_eq!(cursor(&fixture.field, cx), cursor_before);
    assert!(!fixture.field.read_with(cx, |view, _| view.cursor_visible()));
    assert_eq!(fixture.parent_scrolls.get(), 0);
    wheel(cx, inside, 100.0);
    wheel(cx, inside, 100.0);
    assert_eq!(fixture.parent_scrolls.get(), 1);
    assert_eq!(cursor(&fixture.field, cx), cursor_before);
    wheel(cx, inside, -100.0);
    wheel(cx, inside, -100.0);
    assert_eq!(fixture.parent_scrolls.get(), 2);
    assert_eq!(cursor(&fixture.field, cx), cursor_before);
    wheel(cx, inside, 100.0);
    assert!(!fixture.field.read_with(cx, |view, _| view.cursor_visible()));
    cx.simulate_keystrokes("left");
    support::draw(cx);
    assert!(fixture.field.read_with(cx, |view, _| view.cursor_visible()));
}

#[gpui::test]
fn r1_6_wheel_pixels_accumulate_and_drop_on_direction_change(cx: &mut TestAppContext) {
    let text = (0..30)
        .map(|line| format!("line {line} has words"))
        .collect::<Vec<_>>()
        .join("\n");
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::multi_line()).set_value(&text, 0),
        TextFieldProps::new("Wheel").max_height(120.0),
    );
    let cursor_before = cursor(&fixture.field, cx);
    let bounds = cx.debug_bounds("text-field").expect("field bounds");
    let inside = point(bounds.left() + px(20.0), bounds.top() + px(12.0));
    let first_line = |cx: &mut VisualTestContext| {
        fixture
            .field
            .read_with(cx, |view, _| {
                view.visible_rows().first().map(|row| row.line)
            })
            .unwrap_or(0)
    };
    let before = first_line(cx);
    for _ in 0..10 {
        wheel_pixels(cx, inside, 2.0);
    }
    assert_eq!(first_line(cx), before.saturating_sub(1));
    assert_eq!(cursor(&fixture.field, cx), cursor_before);
    assert_eq!(fixture.parent_scrolls.get(), 0);
    for _ in 0..5 {
        wheel_pixels(cx, inside, 2.0);
    }
    assert_eq!(first_line(cx), before.saturating_sub(1));
    wheel_pixels(cx, inside, -2.0);
    for _ in 0..5 {
        wheel_pixels(cx, inside, 2.0);
    }
    assert_eq!(first_line(cx), before.saturating_sub(1));
    assert_eq!(fixture.parent_scrolls.get(), 0);
    for _ in 0..5 {
        wheel_pixels(cx, inside, 2.0);
    }
    assert_eq!(first_line(cx), before.saturating_sub(2));
    assert_eq!(fixture.parent_scrolls.get(), 0);
}
