mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Bounds, ClipboardItem, Context, Entity, EntityInputHandler, FocusHandle, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use raktar_app::OpenPartsState;
use raktar_app::dialog::{Dialog, DialogView};
use raktar_app::text_field::{
    FieldMode, Position, TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey,
    TextKeyEvent, TextModel,
};

struct Harness {
    field: Option<Entity<TextFieldView>>,
    dialog: Option<Entity<DialogView>>,
    other: FocusHandle,
    parent_scrolls: Rc<Cell<usize>>,
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("scroll-root")
            .size_full()
            .relative()
            .on_scroll_wheel(cx.listener(|this, _event: &ScrollEvent, _window, _cx| {
                this.parent_scrolls
                    .set(this.parent_scrolls.get().saturating_add(1));
            }));
        if let Some(field) = self.field.clone() {
            root = root.child(field);
        }
        root = root.child(div().id("other").track_focus(&self.other));
        if let Some(dialog) = self.dialog.clone() {
            root = root.child(dialog);
        }
        root
    }
}

struct Fixture {
    field: Entity<TextFieldView>,
    root: Entity<Harness>,
    other: FocusHandle,
    parts: Entity<OpenPartsState>,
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
        dialog: None,
        other: other_root,
        parent_scrolls: parent_scrolls_root,
    });
    let parts_for_field = parts.clone();
    let field = window.new_window_entity(move |window, cx| {
        TextFieldView::new(window, cx, parts_for_field, model, props)
    });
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
            root,
            other,
            parts,
            parent_scrolls,
        },
        window,
    )
}

fn value(field: &Entity<TextFieldView>, cx: &VisualTestContext) -> String {
    field.read_with(cx, |view, _| view.value())
}

fn cursor(field: &Entity<TextFieldView>, cx: &VisualTestContext) -> Position {
    field.read_with(cx, |view, _| view.cursor())
}

fn selection(
    field: &Entity<TextFieldView>,
    cx: &VisualTestContext,
) -> Option<(Position, Position)> {
    field.read_with(cx, |view, _| view.selection())
}

fn focus(field: &Entity<TextFieldView>, cx: &mut VisualTestContext) {
    field.update_in(cx, |view, window, cx| view.focus(window, cx));
    support::draw(cx);
}

fn last_key(mut next: impl FnMut() -> Option<TextEvent>) -> Option<TextKeyEvent> {
    let mut found = None;
    while let Some(event) = next() {
        if let TextEvent::Key(key) = event {
            found = Some(key);
        }
    }
    found
}

fn type_chars(cx: &mut VisualTestContext, text: &str) {
    for ch in text.chars() {
        if ch == '\n' {
            continue;
        }
        let key = if ch == ' ' {
            "space".to_string()
        } else {
            ch.to_string()
        };
        cx.simulate_keystrokes(&key);
    }
}

fn wheel(cx: &mut VisualTestContext, position: Point<Pixels>, y: f32) {
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0.0, y)),
        ..Default::default()
    });
    support::draw(cx);
}

#[gpui::test]
fn r1_2_input_hooks_handle_utf16_and_multi_unit_chars(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Name"),
    );
    type_chars(cx, "a😀");
    assert_eq!(value(&fixture.field, cx), "a😀");
    assert_eq!(cursor(&fixture.field, cx), Position::new(0, 5));
    let (mid, adjusted, full, length, selected) =
        fixture.field.update_in(cx, |view, window, cx| {
            let mut adjusted = None;
            let mid = view.text_for_range(1..2, &mut adjusted, window, cx);
            let mut full_adjusted = None;
            let full = view.text_for_range(0..3, &mut full_adjusted, window, cx);
            let length = view.text_length_utf16(window, cx);
            let selected = view.selected_text_range(true, window, cx);
            (mid, adjusted, full, length, selected)
        });
    assert_eq!(mid, Some(String::new()));
    assert_eq!(adjusted, Some(1..1));
    assert_eq!(full, Some("a😀".to_string()));
    assert_eq!(length, Some(3));
    assert!(selected.is_some_and(|value| value.range == (3..3)));
}

#[gpui::test]
fn r1_4_composition_start_change_end_is_one_undo_step(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Name"),
    );
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "に", None, window, cx);
    });
    support::draw(cx);
    assert!(fixture.field.read_with(cx, |view, _| view.is_composing()));
    assert_eq!(
        fixture
            .field
            .read_with(cx, |view, _| view.composition_range()),
        Some((Position::new(0, 0), Position::new(0, 3)))
    );
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(Some(0..1), "にほ", Some(0..2), window, cx);
    });
    assert_eq!(value(&fixture.field, cx), "にほ");
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_text_in_range(Some(0..2), "日本", window, cx);
    });
    support::draw(cx);
    assert_eq!(value(&fixture.field, cx), "日本");
    assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
    assert_eq!(fixture.field.read_with(cx, |view, _| view.undo_depth()), 1);
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(value(&fixture.field, cx), "");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(value(&fixture.field, cx), "日本");
}

#[gpui::test]
fn r1_4_composition_escape_cancel_blur_and_owner_value(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Name"),
    );
    let mut events = cx.events::<TextEvent, TextFieldView>(&fixture.field);
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "か", None, window, cx);
        view.replace_and_mark_text_in_range(None, "かき", None, window, cx);
    });
    support::press(cx, "escape");
    assert_eq!(value(&fixture.field, cx), "");
    assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
    assert!(last_key(|| events.try_recv().ok()).is_none());
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "さ", None, window, cx);
    });
    cx.update(|window, cx| window.focus(&fixture.other, cx));
    support::draw(cx);
    assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
    assert_eq!(value(&fixture.field, cx), "さ");
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "い", None, window, cx);
        view.set_value("new", window, cx);
    });
    assert_eq!(value(&fixture.field, cx), "new");
    assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "う", None, window, cx);
        view.restore_value("back", window, cx);
    });
    assert_eq!(value(&fixture.field, cx), "back");
    assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
}

#[gpui::test]
fn r1_6_copy_cut_paste_and_single_line_breaks(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()).set_value("hello world", 0),
        TextFieldProps::new("Name"),
    );
    focus(&fixture.field, cx);
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("hello world"));
    cx.simulate_keystrokes("ctrl-x");
    assert_eq!(value(&fixture.field, cx), "");
    cx.write_to_clipboard(ClipboardItem::new_string("a\nb\r\nc\rd".to_string()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(value(&fixture.field, cx), "a b c d");
    cx.write_to_clipboard(ClipboardItem::new_string("x\ny".to_string()));
    fixture.field.update_in(cx, |view, window, cx| {
        let item = ClipboardItem::new_string("x\ny".to_string());
        view.paste(item, window, cx);
    });
    assert_eq!(value(&fixture.field, cx), "a b c dx y");
}

#[gpui::test]
fn r1_6_multiline_paste_keeps_lines(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::multi_line()),
        TextFieldProps::new("Message"),
    );
    fixture.field.update_in(cx, |view, window, cx| {
        view.paste(ClipboardItem::new_string("x\ny".to_string()), window, cx);
    });
    assert_eq!(value(&fixture.field, cx), "x\ny");
    assert_eq!(cursor(&fixture.field, cx), Position::new(1, 1));
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"MultilineTextInput\""));
}

#[gpui::test]
fn r1_7_mouse_click_double_triple_shift_and_drag_outside(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()).set_value("hello world", 0),
        TextFieldProps::new("Name").width(400.0),
    );
    let bounds = cx.debug_bounds("text-field").expect("field bounds");
    let inside = point(bounds.left() + px(10.0), bounds.top() + px(12.0));
    cx.simulate_click(inside, Modifiers::none());
    assert_eq!(cursor(&fixture.field, cx), Position::new(0, 0));
    double_click(cx, inside);
    assert_eq!(
        selection(&fixture.field, cx),
        Some((Position::new(0, 0), Position::new(0, 5)))
    );
    triple_click(cx, inside);
    assert_eq!(
        selection(&fixture.field, cx),
        Some((Position::new(0, 0), Position::new(0, 11)))
    );
    let right = point(bounds.right() - px(2.0), inside.y);
    cx.simulate_click(inside, Modifiers::none());
    shift_click(cx, right);
    assert_eq!(
        selection(&fixture.field, cx),
        Some((Position::new(0, 0), Position::new(0, 11)))
    );
    cx.simulate_mouse_down(inside, MouseButton::Left, Modifiers::none());
    let outside = point(bounds.right() + px(100.0), inside.y);
    cx.simulate_mouse_move(outside, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
    assert_eq!(
        selection(&fixture.field, cx),
        Some((Position::new(0, 0), Position::new(0, 11)))
    );
}

fn click_with_count(cx: &mut VisualTestContext, position: Point<Pixels>, count: usize) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: count,
    });
}

fn double_click(cx: &mut VisualTestContext, position: Point<Pixels>) {
    click_with_count(cx, position, 2);
}

fn triple_click(cx: &mut VisualTestContext, position: Point<Pixels>) {
    click_with_count(cx, position, 3);
}

fn shift_click(cx: &mut VisualTestContext, position: Point<Pixels>) {
    let modifiers = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers,
        click_count: 1,
    });
}

#[gpui::test]
fn r1_10_enter_reports_modifiers_repeat_and_line_break(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::multi_line()),
        TextFieldProps::new("Message"),
    );
    let mut events = cx.events::<TextEvent, TextFieldView>(&fixture.field);
    support::press(cx, "enter");
    let plain = last_key(|| events.try_recv().ok()).expect("enter event");
    assert_eq!(plain.key, TextKey::Enter);
    assert!(!plain.shift && !plain.alt && !plain.primary && !plain.repeat);
    assert!(!plain.composition_open);
    assert_eq!(value(&fixture.field, cx), "");
    cx.simulate_keystrokes("shift-enter");
    let shifted = last_key(|| events.try_recv().ok()).expect("shift enter");
    assert!(shifted.shift && shifted.key == TextKey::Enter);
    cx.simulate_keystrokes("alt-enter");
    let alt = last_key(|| events.try_recv().ok()).expect("alt enter");
    assert!(alt.alt && alt.key == TextKey::Enter);
    cx.simulate_keystrokes("ctrl-enter");
    let primary = last_key(|| events.try_recv().ok()).expect("primary enter");
    assert!(primary.primary && primary.key == TextKey::Enter);
    support::key_down(cx, "enter", true);
    support::key_up(cx, "enter");
    let repeat = last_key(|| events.try_recv().ok()).expect("repeat enter");
    assert!(repeat.repeat);
    fixture.field.update_in(cx, |view, window, cx| {
        view.insert_line_break(window, cx);
    });
    assert_eq!(value(&fixture.field, cx), "\n");
}

#[gpui::test]
fn r1_10_enter_during_composition_ends_it_only(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::multi_line()),
        TextFieldProps::new("Message"),
    );
    let mut events = cx.events::<TextEvent, TextFieldView>(&fixture.field);
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "あ", None, window, cx);
    });
    support::press(cx, "enter");
    let event = last_key(|| events.try_recv().ok()).expect("enter event");
    assert!(event.key == TextKey::Enter && event.composition_open);
    assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
    assert_eq!(value(&fixture.field, cx), "あ");
}

#[gpui::test]
fn r1_10_tab_leaves_field_and_emits_event(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Name"),
    );
    let mut events = cx.events::<TextEvent, TextFieldView>(&fixture.field);
    let focus_handle = fixture
        .field
        .read_with(cx, |view, _| view.focus_handle().clone());
    cx.simulate_keystrokes("tab");
    let event = last_key(|| events.try_recv().ok()).expect("tab event");
    assert!(event.key == TextKey::Tab && !event.shift);
    assert!(!cx.update(|window, _| focus_handle.is_focused(window)));
    assert_eq!(value(&fixture.field, cx), "");
}

#[gpui::test]
fn r1_10_escape_uses_shared_open_parts(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Name"),
    );
    let dialog = cx
        .cx
        .update(|cx| cx.new(|cx| DialogView::new(cx, fixture.parts.clone())));
    let dialog_for_root = dialog.clone();
    fixture.root.update_in(cx, |harness, _window, _cx| {
        harness.dialog = Some(dialog_for_root);
    });
    support::draw(cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.open(Dialog::new("Title", "Text", "Confirm"), window, cx);
    });
    support::draw(cx);
    focus(&fixture.field, cx);
    let mut events = cx.events::<TextEvent, TextFieldView>(&fixture.field);
    support::press(cx, "escape");
    support::draw(cx);
    assert!(!dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(last_key(|| events.try_recv().ok()).is_none());
    support::press(cx, "escape");
    let event = last_key(|| events.try_recv().ok()).expect("escape event");
    assert!(event.key == TextKey::Escape && !event.composition_open);
}

#[gpui::test]
fn r1_10_escape_cancels_composition_before_open_parts(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Name"),
    );
    let dialog = cx
        .cx
        .update(|cx| cx.new(|cx| DialogView::new(cx, fixture.parts.clone())));
    let dialog_for_root = dialog.clone();
    fixture.root.update_in(cx, |harness, _window, _cx| {
        harness.dialog = Some(dialog_for_root);
    });
    support::draw(cx);
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.open(Dialog::new("Title", "Text", "Confirm"), window, cx);
    });
    support::draw(cx);
    focus(&fixture.field, cx);
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_and_mark_text_in_range(None, "あ", None, window, cx);
    });
    let mut events = cx.events::<TextEvent, TextFieldView>(&fixture.field);
    support::press(cx, "escape");
    assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
    assert_eq!(value(&fixture.field, cx), "");
    assert!(dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(last_key(|| events.try_recv().ok()).is_none());
}

#[gpui::test]
fn r1_10_focus_in_and_focus_out_events(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::single_line()),
        TextFieldProps::new("Name"),
    );
    let mut events = cx.events::<TextEvent, TextFieldView>(&fixture.field);
    cx.update(|window, cx| window.focus(&fixture.other, cx));
    support::draw(cx);
    let mut saw_out = false;
    while let Ok(event) = events.try_recv() {
        if event == TextEvent::FocusOut {
            saw_out = true;
        }
    }
    assert!(saw_out);
    focus(&fixture.field, cx);
    let mut saw_in = false;
    while let Ok(event) = events.try_recv() {
        if event == TextEvent::FocusIn {
            saw_in = true;
        }
    }
    assert!(saw_in);
}

#[gpui::test]
fn r1_11_disabled_field_takes_no_edit_anywhere(cx: &mut TestAppContext) {
    let model =
        TextModel::new(TextConfig::single_line().mode(FieldMode::Disabled)).set_value("secret", 0);
    let (fixture, cx) = setup(cx, model, TextFieldProps::new("Secret"));
    cx.write_to_clipboard(ClipboardItem::new_string("paste".to_string()));
    cx.simulate_keystrokes("x");
    cx.simulate_keystrokes("ctrl-v ctrl-z backspace");
    fixture.field.update_in(cx, |view, window, cx| {
        view.replace_text_in_range(None, "y", window, cx);
        view.paste(ClipboardItem::new_string("z".to_string()), window, cx);
    });
    assert_eq!(value(&fixture.field, cx), "secret");
    let accepts = fixture
        .field
        .update_in(cx, |view, window, cx| view.accepts_text_input(window, cx));
    assert!(!accepts);
}

#[gpui::test]
fn r1_11_read_only_and_invalid_forms_have_marks(cx: &mut TestAppContext) {
    let model =
        TextModel::new(TextConfig::single_line().mode(FieldMode::ReadOnly)).set_value("keep", 0);
    let (fixture, cx) = setup(cx, model, TextFieldProps::new("Read only").invalid(true));
    cx.simulate_keystrokes("x");
    cx.simulate_keystrokes("ctrl-v ctrl-x backspace");
    assert_eq!(value(&fixture.field, cx), "keep");
    cx.simulate_keystrokes("ctrl-a ctrl-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("keep"));
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"label\": \"Read only\""));
    assert!(tree.contains("Read only"));
    assert!(tree.contains("Read only, Invalid value"));
    assert!(tree.contains("\"value\": \"keep\""));
}

#[gpui::test]
fn r1_11_disabled_form_has_description(cx: &mut TestAppContext) {
    let model = TextModel::new(TextConfig::single_line().mode(FieldMode::Disabled));
    let (_fixture, cx) = setup(cx, model, TextFieldProps::new("Disabled field"));
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"TextInput\""));
    assert!(tree.contains("\"label\": \"Disabled field\""));
    assert!(tree.contains("Disabled"));
}

fn drive_mutating_hooks(field: &Entity<TextFieldView>, cx: &mut VisualTestContext) {
    field.update_in(cx, |view, window, cx| {
        view.replace_text_in_range(None, "x", window, cx);
        view.replace_and_mark_text_in_range(None, "y", None, window, cx);
        view.unmark_text(window, cx);
        view.paste(ClipboardItem::new_string("z".to_string()), window, cx);
        view.set_selected_text_range(0..1, window, cx);
    });
    support::draw(cx);
}

#[gpui::test]
fn r1_11_input_hooks_do_nothing_in_disabled_and_read_only_modes(cx: &mut TestAppContext) {
    for mode in [FieldMode::Disabled, FieldMode::ReadOnly] {
        let model = TextModel::new(TextConfig::single_line().mode(mode)).set_value("keep", 0);
        let (fixture, cx) = setup(cx, model, TextFieldProps::new("Mode"));
        drive_mutating_hooks(&fixture.field, cx);
        assert_eq!(value(&fixture.field, cx), "keep");
        assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
        assert_eq!(selection(&fixture.field, cx), None);
    }
}

#[gpui::test]
fn r1_11_mode_change_ends_composition_and_blocks_hooks(cx: &mut TestAppContext) {
    for mode in [FieldMode::Disabled, FieldMode::ReadOnly] {
        let (fixture, cx) = setup(
            cx,
            TextModel::new(TextConfig::single_line()),
            TextFieldProps::new("Mode"),
        );
        fixture.field.update_in(cx, |view, window, cx| {
            view.replace_and_mark_text_in_range(None, "あ", None, window, cx);
        });
        support::draw(cx);
        assert!(fixture.field.read_with(cx, |view, _| view.is_composing()));
        fixture
            .field
            .update_in(cx, |view, window, cx| view.set_mode(mode, window, cx));
        support::draw(cx);
        assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
        assert_eq!(value(&fixture.field, cx), "あ");
        drive_mutating_hooks(&fixture.field, cx);
        assert_eq!(value(&fixture.field, cx), "あ");
        assert!(!fixture.field.read_with(cx, |view, _| view.is_composing()));
    }
}

fn hidden_hooks_are_none(field: &Entity<TextFieldView>, cx: &mut VisualTestContext) -> bool {
    field.update_in(cx, |view, window, cx| {
        let mut adjusted = None;
        let text = view
            .text_for_range(0..1, &mut adjusted, window, cx)
            .is_none();
        let selected = view.selected_text_range(true, window, cx).is_none();
        let marked = view.marked_text_range(window, cx).is_none();
        let length = view.text_length_utf16(window, cx).is_none();
        let bounds = view
            .bounds_for_range(
                0..0,
                Bounds::new(point(px(0.0), px(0.0)), size(px(1.0), px(1.0))),
                window,
                cx,
            )
            .is_none();
        let point_ok = view
            .character_index_for_point(point(px(0.0), px(0.0)), window, cx)
            .is_none();
        text && selected && marked && length && bounds && point_ok
    })
}

#[gpui::test]
fn r1_12_hidden_field_never_gives_value_out(cx: &mut TestAppContext) {
    let model = TextModel::new(TextConfig::single_line().hidden()).set_value("secret word", 0);
    let (fixture, cx) = setup(cx, model, TextFieldProps::new("Password"));
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"TextInput\""));
    assert!(tree.contains("\"label\": \"Password\""));
    assert!(!tree.contains("secret"));
    assert!(!tree.contains("\"value\""));
    cx.write_to_clipboard(ClipboardItem::new_string("sentinel".to_string()));
    cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-x");
    let clip = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(clip.as_deref(), Some("sentinel"));
    assert_eq!(value(&fixture.field, cx), "secret word");
    assert!(hidden_hooks_are_none(&fixture.field, cx));
    cx.simulate_keystrokes("right ctrl-left");
    assert_eq!(cursor(&fixture.field, cx), Position::new(0, 10));
}

#[gpui::test]
fn r1_9_key_press_shapes_one_line_and_draws_only_visible_lines(cx: &mut TestAppContext) {
    let text = "ab\n".repeat(59_999) + "ab";
    let model = TextModel::new(TextConfig::multi_line()).set_value(&text, 0);
    let (fixture, cx) = setup(
        cx,
        model,
        TextFieldProps::new("Long").width(800.0).max_height(200.0),
    );
    fixture
        .field
        .update_in(cx, |view, _window, _cx| view.reset_render_stats());
    cx.simulate_keystrokes("x");
    support::draw(cx);
    assert!(value(&fixture.field, cx).ends_with("abx"));
    let stats = fixture.field.read_with(cx, |view, _| view.render_stats());
    let visible = fixture
        .field
        .read_with(cx, |view, _| view.visible_rows().len());
    assert_eq!(stats.shaped_lines, 1);
    assert_eq!(stats.drawn_lines, visible * stats.frames);
    assert!(visible < 60_000);
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::multi_line()).set_value(&"a".repeat(120_000), 0),
        TextFieldProps::new("Wide").width(300.0).max_height(208.0),
    );
    fixture
        .field
        .update_in(cx, |view, _window, _cx| view.reset_render_stats());
    cx.simulate_keystrokes("x");
    support::draw(cx);
    assert!(value(&fixture.field, cx).ends_with("ax"));
    let stats = fixture.field.read_with(cx, |view, _| view.render_stats());
    let visible = fixture
        .field
        .read_with(cx, |view, _| view.visible_rows().len());
    assert_eq!(stats.shaped_lines, 1);
    assert_eq!(stats.drawn_lines, visible * stats.frames);
    assert!(visible <= 12);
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
fn r1_8_growth_and_width_change_keep_cursor_visible(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(
        cx,
        TextModel::new(TextConfig::multi_line()),
        TextFieldProps::new("Message")
            .width(200.0)
            .max_height(120.0),
    );
    for _ in 0..12 {
        cx.simulate_keystrokes("l i n e");
        fixture
            .field
            .update_in(cx, |view, window, cx| view.insert_line_break(window, cx));
        assert!(fixture.field.read_with(cx, |view, _| view.cursor_visible()));
    }
    support::draw(cx);
    assert!(fixture.field.read_with(cx, |view, _| view.cursor_visible()));
    let height = fixture.field.read_with(cx, |view, _| view.layout_height());
    assert!(height > 0.0);
    fixture.field.update_in(cx, |view, window, cx| {
        view.set_width(80.0, window, cx);
    });
    support::draw(cx);
    assert!(fixture.field.read_with(cx, |view, _| view.cursor_visible()));
}
