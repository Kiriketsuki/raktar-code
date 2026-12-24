mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{Context, Entity, KeyDownEvent, Render, TestAppContext, VisualTestContext, Window, div};
use raktar_app::shortcuts::Platform;
use raktar_app::stop_shortcut::{
    StopFocusPlace, StopKeyEvent, StopModifiers, StopShortcutDecision, stop_shortcut_decision,
    stop_work_chords,
};
use raktar_app::text_field::{TextConfig, TextFieldProps, TextFieldView, TextModel};

struct EscapeHarness {
    field: Option<Entity<TextFieldView>>,
    stops: Rc<Cell<usize>>,
}

impl Render for EscapeHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let stops = self.stops.clone();
        let mut root = div()
            .size_full()
            .on_key_down(move |event: &KeyDownEvent, _window, _cx| {
                let modifiers = event.keystroke.modifiers;
                let key_event = StopKeyEvent {
                    key: event.keystroke.key.to_string(),
                    modifiers: StopModifiers {
                        control: modifiers.control,
                        alt: modifiers.alt,
                        shift: modifiers.shift,
                        platform: modifiers.platform,
                        function: modifiers.function,
                    },
                    repeat: event.is_held,
                    composition_open: false,
                    open_parts_free: true,
                    focus: StopFocusPlace::Other,
                    settings_screen_open: false,
                    work_can_stop: true,
                    connected: true,
                };
                let chords = stop_work_chords(None);
                if stop_shortcut_decision(&chords, &key_event, Platform::current())
                    == StopShortcutDecision::Stop
                {
                    stops.set(stops.get() + 1);
                }
            });
        if let Some(field) = self.field.clone() {
            root = root.child(field);
        }
        root
    }
}

fn setup(
    cx: &mut TestAppContext,
    composer_mode: bool,
) -> (
    Entity<TextFieldView>,
    Rc<Cell<usize>>,
    &mut VisualTestContext,
) {
    let parts = support::open_parts(cx);
    let stops = Rc::new(Cell::new(0));
    let stops_for_window = stops.clone();
    let (root, window) = cx.add_window_view(move |_window, _cx| EscapeHarness {
        field: None,
        stops: stops_for_window,
    });
    let model = TextModel::new(TextConfig::single_line());
    let props = TextFieldProps::new("Title").composer_mode(composer_mode);
    let field = window
        .new_window_entity(move |window, cx| TextFieldView::new(window, cx, parts, model, props));
    let field_for_window = field.clone();
    root.update_in(window, |harness, _window, _cx| {
        harness.field = Some(field_for_window);
    });
    support::activate(window);
    field.update_in(window, |view, window, cx| view.focus(window, cx));
    support::draw(window);
    (field, stops, window)
}

#[gpui::test]
fn u1_escape_in_other_text_field_does_not_reach_root_stop(cx: &mut TestAppContext) {
    let (_field, stops, window) = setup(cx, false);
    support::press(window, "escape");
    support::draw(window);
    assert_eq!(stops.get(), 0);
}

#[gpui::test]
fn u1_escape_in_composer_field_reaches_root_stop(cx: &mut TestAppContext) {
    let (_field, stops, window) = setup(cx, true);
    support::press(window, "escape");
    support::draw(window);
    assert_eq!(stops.get(), 1);
}
