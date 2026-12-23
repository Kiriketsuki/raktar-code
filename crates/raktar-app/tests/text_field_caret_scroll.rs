mod support;

use gpui::prelude::*;
use gpui::{
    Bounds, Context, Entity, EntityInputHandler, FocusHandle, Pixels, TestAppContext,
    VisualTestContext, Window, div,
};
use raktar_app::OpenPartsState;
use raktar_app::text_field::{Position, TextConfig, TextFieldProps, TextFieldView, TextModel};

struct Harness {
    field: Option<Entity<TextFieldView>>,
    _other: FocusHandle,
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative();
        if let Some(field) = self.field.clone() {
            root = root.child(field);
        }
        root.child(div().id("other").track_focus(&self._other))
    }
}

fn setup(
    cx: &mut TestAppContext,
    model: TextModel,
    props: TextFieldProps,
) -> (Entity<TextFieldView>, &mut VisualTestContext) {
    let parts = support::open_parts(cx);
    let other = cx.update(|cx| cx.focus_handle().tab_stop(true));
    let other_root = other.clone();
    let (root, window) = cx.add_window_view(move |_window, _cx| Harness {
        field: None,
        _other: other_root,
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
    (field, window)
}

fn assert_inside(inner: Bounds<Pixels>, outer: Bounds<Pixels>, name: &str) {
    assert!(inner.left() >= outer.left(), "{name} left");
    assert!(inner.right() <= outer.right(), "{name} right");
    assert!(inner.top() >= outer.top(), "{name} top");
    assert!(inner.bottom() <= outer.bottom(), "{name} bottom");
}

fn check_caret(
    field: &Entity<TextFieldView>,
    cx: &mut VisualTestContext,
    field_bounds: Bounds<Pixels>,
    near_right: bool,
) -> Bounds<Pixels> {
    let caret = field
        .read_with(cx, |view, _| view.paint_marks())
        .caret
        .expect("caret mark");
    assert_inside(caret, field_bounds, "caret");
    if near_right {
        assert!(caret.left().as_f32() > field_bounds.center().x.as_f32());
    } else {
        assert!(caret.left().as_f32() <= field_bounds.left().as_f32() + 12.0);
    }
    let range = field.update_in(cx, |view, window, cx| {
        view.selected_text_range(true, window, cx)
            .expect("selected range")
            .range
    });
    let candidate = field
        .update_in(cx, |view, window, cx| {
            view.bounds_for_range(range, field_bounds, window, cx)
        })
        .expect("bounds result")
        .expect("candidate bounds");
    assert_inside(candidate, field_bounds, "candidate");
    assert!((candidate.left().as_f32() - caret.left().as_f32()).abs() < 0.5);
    assert!((candidate.top().as_f32() - caret.top().as_f32()).abs() < 0.5);
    caret
}

fn check_selection(
    field: &Entity<TextFieldView>,
    cx: &mut VisualTestContext,
    field_bounds: Bounds<Pixels>,
) {
    let selection = field
        .read_with(cx, |view, _| view.paint_marks())
        .selection
        .expect("selection mark");
    assert_inside(selection, field_bounds, "selection");
    assert!(selection.left().as_f32() <= field_bounds.left().as_f32() + 12.0);
    assert!(selection.right().as_f32() >= field_bounds.right().as_f32() - 12.0);
}

fn check_composition(
    field: &Entity<TextFieldView>,
    cx: &mut VisualTestContext,
    field_bounds: Bounds<Pixels>,
    near_right: bool,
) {
    let marks = field.read_with(cx, |view, _| view.paint_marks());
    let mark = marks.composition.expect("composition mark");
    let caret = marks.caret.expect("caret mark");
    assert_inside(mark, field_bounds, "composition");
    assert_inside(caret, field_bounds, "caret");
    if near_right {
        assert!(mark.right().as_f32() > field_bounds.center().x.as_f32());
    } else {
        assert!(mark.left().as_f32() <= field_bounds.left().as_f32() + 12.0);
    }
    assert!((mark.right().as_f32() - caret.left().as_f32()).abs() < 0.5);
}

#[gpui::test]
fn r1_1_long_line_marks_follow_sideways_scroll(cx: &mut TestAppContext) {
    let (field, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Path").width(300.0),
    );
    let keys = "a ".repeat(59) + "a";
    cx.simulate_keystrokes(&keys);
    support::draw(cx);
    let field_bounds = cx.debug_bounds("text-field").expect("field bounds");
    check_caret(&field, cx, field_bounds, true);
    field.update_in(cx, |view, window, cx| {
        view.set_selected_text_range(0..60, window, cx);
    });
    support::draw(cx);
    check_selection(&field, cx, field_bounds);
    cx.simulate_keystrokes("right");
    support::draw(cx);
    field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "b", None, window, cx);
    });
    support::draw(cx);
    check_caret(&field, cx, field_bounds, true);
    check_composition(&field, cx, field_bounds, true);
    support::press(cx, "escape");
    support::draw(cx);
    cx.simulate_keystrokes("home");
    support::draw(cx);
    check_caret(&field, cx, field_bounds, false);
    cx.simulate_keystrokes("end");
    cx.simulate_keystrokes("shift-home");
    support::draw(cx);
    check_selection(&field, cx, field_bounds);
    assert_eq!(
        field.read_with(cx, |view, _| view.cursor()),
        Position::new(0, 0)
    );
    cx.simulate_keystrokes("left");
    support::draw(cx);
    check_caret(&field, cx, field_bounds, false);
    field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "c", None, window, cx);
    });
    support::draw(cx);
    check_composition(&field, cx, field_bounds, false);
}
