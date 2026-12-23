mod support;

use gpui::prelude::*;
use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, Modifiers, TestAppContext, VisualTestContext,
    Window, div, point, px,
};
use raktar_app::dialog::{Dialog, DialogEvent, DialogView};
use raktar_app::menu::{MenuEntry, MenuEvent, MenuView};
use raktar_app::{OpenPartsState, escape_is_free};
use std::cell::Cell;
use std::rc::Rc;

struct Harness {
    dialog: Entity<DialogView>,
    menu: Entity<MenuView>,
    background: FocusHandle,
    state: Entity<OpenPartsState>,
    stops: Rc<Cell<usize>>,
    keys: Rc<Cell<usize>>,
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        let stops = self.stops.clone();
        let keys = self.keys.clone();
        div()
            .size_full()
            .relative()
            .on_key_down(move |event: &KeyDownEvent, _window, cx| {
                keys.set(keys.get() + 1);
                let plain = event.keystroke.key.as_str() == "escape"
                    && !event.keystroke.modifiers.modified();
                if plain && escape_is_free(&state, event.is_held, cx) {
                    stops.set(stops.get() + 1);
                }
            })
            .child(div().id("background").track_focus(&self.background))
            .child(self.dialog.clone())
            .child(
                div()
                    .absolute()
                    .top(px(10.))
                    .left(px(10.))
                    .child(self.menu.clone()),
            )
    }
}

struct Fixture {
    dialog: Entity<DialogView>,
    menu: Entity<MenuView>,
    state: Entity<OpenPartsState>,
    background: FocusHandle,
    stops: Rc<Cell<usize>>,
    keys: Rc<Cell<usize>>,
}

fn setup(cx: &mut TestAppContext) -> (Fixture, &mut VisualTestContext) {
    let state = support::open_parts(cx);
    let dialog_parts = state.clone();
    let menu_parts = state.clone();
    let dialog = cx.update(move |cx| cx.new(move |cx| DialogView::new(cx, dialog_parts)));
    let menu = cx.update(move |cx| cx.new(move |cx| MenuView::new(cx, menu_parts)));
    let background = cx.update(|cx| cx.focus_handle());
    let stops = Rc::new(Cell::new(0));
    let keys = Rc::new(Cell::new(0));
    let dialog_for_window = dialog.clone();
    let menu_for_window = menu.clone();
    let state_for_window = state.clone();
    let background_for_window = background.clone();
    let stops_for_window = stops.clone();
    let keys_for_window = keys.clone();
    let (_, window) = cx.add_window_view(move |_window, _cx| Harness {
        dialog: dialog_for_window,
        menu: menu_for_window,
        background: background_for_window,
        state: state_for_window,
        stops: stops_for_window,
        keys: keys_for_window,
    });
    window.update(|window, cx| window.focus(&background, cx));
    (
        Fixture {
            dialog,
            menu,
            state,
            background,
            stops,
            keys,
        },
        window,
    )
}

fn open_dialog(dialog: &Entity<DialogView>, cx: &mut VisualTestContext) {
    let model = Dialog::new("Delete thread", "This clears history.", "Delete");
    dialog.update_in(cx, |dialog, window, cx| dialog.open(model, window, cx));
    support::draw(cx);
}

fn open_menu(menu: &Entity<MenuView>, cx: &mut VisualTestContext) {
    menu.update_in(cx, |menu, window, cx| {
        menu.open(
            vec![MenuEntry::new("Rename"), MenuEntry::new("Delete")],
            window,
            cx,
        )
    });
    support::draw(cx);
}

fn stack_top(state: &Entity<OpenPartsState>, cx: &VisualTestContext) -> Option<String> {
    state.read_with(cx, |state, _| state.top().map(str::to_string))
}

fn stack_len(state: &Entity<OpenPartsState>, cx: &VisualTestContext) -> usize {
    state.read_with(cx, |state, _| state.len())
}

fn escape_free(state: &Entity<OpenPartsState>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, app| escape_is_free(state, false, app))
}

#[gpui::test]
fn a25_menu_over_dialog_escape_closes_top_and_repeat_stays(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(cx);
    support::activate(cx);
    let mut menu_events = cx.events::<MenuEvent, MenuView>(&fixture.menu);
    let mut dialog_events = cx.events::<DialogEvent, DialogView>(&fixture.dialog);
    open_dialog(&fixture.dialog, cx);
    open_menu(&fixture.menu, cx);
    support::key_down(cx, "escape", false);
    support::draw(cx);
    assert_eq!(menu_events.try_recv().ok(), Some(MenuEvent::Dismissed));
    assert!(!fixture.menu.read_with(cx, |menu, _| menu.is_open()));
    assert!(fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(stack_top(&fixture.state, cx).is_some_and(|id| id.starts_with("dialog-")));
    support::key_down(cx, "escape", true);
    support::draw(cx);
    assert!(fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert_eq!(stack_len(&fixture.state, cx), 1);
    assert_eq!(fixture.stops.get(), 0);
    support::key_up(cx, "escape");
    support::press(cx, "escape");
    support::draw(cx);
    assert_eq!(dialog_events.try_recv().ok(), Some(DialogEvent::Cancelled));
    assert!(!fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(fixture.state.read_with(cx, |state, _| state.is_empty()));
    assert!(cx.update(|window, _| fixture.background.is_focused(window)));
}

#[gpui::test]
fn a25_shift_escape_does_not_close_parts_and_goes_on(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(cx);
    support::activate(cx);
    open_dialog(&fixture.dialog, cx);
    open_menu(&fixture.menu, cx);
    let keys_before = fixture.keys.get();
    cx.simulate_keystrokes("shift-escape");
    support::draw(cx);
    assert!(fixture.menu.read_with(cx, |menu, _| menu.is_open()));
    assert!(fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert_eq!(stack_len(&fixture.state, cx), 2);
    assert_eq!(fixture.stops.get(), 0);
    assert!(fixture.keys.get() > keys_before);
}

#[gpui::test]
fn a25_lower_part_closes_then_escape_closes_remaining_top(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(cx);
    support::activate(cx);
    open_dialog(&fixture.dialog, cx);
    open_menu(&fixture.menu, cx);
    fixture
        .dialog
        .update_in(cx, |dialog, window, cx| dialog.close(window, cx));
    support::draw(cx);
    assert!(!fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(fixture.menu.read_with(cx, |menu, _| menu.is_open()));
    assert_eq!(stack_len(&fixture.state, cx), 1);
    assert!(stack_top(&fixture.state, cx).is_some_and(|id| id.starts_with("menu-")));
    support::press(cx, "escape");
    support::draw(cx);
    assert!(!fixture.menu.read_with(cx, |menu, _| menu.is_open()));
    assert!(fixture.state.read_with(cx, |state, _| state.is_empty()));
}

#[gpui::test]
fn a25_press_outside_menu_then_escape_closes_dialog(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(cx);
    support::activate(cx);
    open_dialog(&fixture.dialog, cx);
    open_menu(&fixture.menu, cx);
    let mut menu_events = cx.events::<MenuEvent, MenuView>(&fixture.menu);
    cx.simulate_click(point(px(1500.), px(900.)), Modifiers::none());
    support::draw(cx);
    assert_eq!(menu_events.try_recv().ok(), Some(MenuEvent::Dismissed));
    assert!(!fixture.menu.read_with(cx, |menu, _| menu.is_open()));
    assert!(fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(stack_top(&fixture.state, cx).is_some_and(|id| id.starts_with("dialog-")));
    support::press(cx, "escape");
    support::draw(cx);
    assert!(!fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(fixture.state.read_with(cx, |state, _| state.is_empty()));
}

#[gpui::test]
fn a25_repeat_after_last_close_is_not_free_for_stop(cx: &mut TestAppContext) {
    let (fixture, cx) = setup(cx);
    support::activate(cx);
    open_dialog(&fixture.dialog, cx);
    support::press(cx, "escape");
    support::draw(cx);
    assert!(!fixture.dialog.read_with(cx, |dialog, _| dialog.is_open()));
    support::key_down(cx, "escape", true);
    assert_eq!(fixture.stops.get(), 0);
    support::key_up(cx, "escape");
    support::press(cx, "escape");
    assert_eq!(fixture.stops.get(), 1);
}

struct PlainRoot;

impl Render for PlainRoot {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

#[gpui::test]
fn a25_dropped_menu_view_leaves_state_and_frees_escape(cx: &mut TestAppContext) {
    let state = support::open_parts(cx);
    let (_, cx) = cx.add_window_view(|_window, _cx| PlainRoot);
    support::activate(cx);
    let parts = state.clone();
    let view = cx.new_window_entity(move |_window, cx| MenuView::new(cx, parts));
    cx.update_window_entity(&view, |menu, window, cx| {
        menu.open(vec![MenuEntry::new("Rename")], window, cx)
    });
    assert_eq!(stack_len(&state, cx), 1);
    assert!(!escape_free(&state, cx));
    drop(view);
    cx.update(|_, _| {});
    cx.run_until_parked();
    assert!(state.read_with(cx, |state, _| state.is_empty()));
    assert!(escape_free(&state, cx));
}

struct DropHarness {
    lower: Entity<DialogView>,
    top: Option<Entity<DialogView>>,
    background: FocusHandle,
}

impl Render for DropHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .size_full()
            .relative()
            .child(div().id("background").track_focus(&self.background))
            .child(self.lower.clone());
        if let Some(top) = self.top.clone() {
            root = root.child(top);
        }
        root.into_any_element()
    }
}

struct DropFixture {
    root: Entity<DropHarness>,
    lower: Entity<DialogView>,
    top: Entity<DialogView>,
    background: FocusHandle,
    state: Entity<OpenPartsState>,
}

fn drop_fixture(cx: &mut TestAppContext) -> (DropFixture, &mut VisualTestContext) {
    let state = support::open_parts(cx);
    let lower_parts = state.clone();
    let top_parts = state.clone();
    let lower = cx.update(move |cx| cx.new(move |cx| DialogView::new(cx, lower_parts)));
    let top = cx.update(move |cx| cx.new(move |cx| DialogView::new(cx, top_parts)));
    let background = cx.update(|cx| cx.focus_handle());
    let lower_for_window = lower.clone();
    let top_for_window = top.clone();
    let background_for_window = background.clone();
    let (root, window) = cx.add_window_view(move |_window, _cx| DropHarness {
        lower: lower_for_window,
        top: Some(top_for_window),
        background: background_for_window,
    });
    window.update(|window, cx| window.focus(&background, cx));
    (
        DropFixture {
            root,
            lower,
            top,
            background,
            state,
        },
        window,
    )
}

#[gpui::test]
fn a25_dropped_busy_dialog_leaves_state_and_lower_closes_first(cx: &mut TestAppContext) {
    let (fixture, cx) = drop_fixture(cx);
    support::activate(cx);
    let DropFixture {
        root,
        lower,
        top,
        background,
        state,
    } = fixture;
    let mut events = cx.events::<DialogEvent, DialogView>(&lower);
    let lower_model = Dialog::new("Lower", "Lower text", "Close lower");
    lower.update_in(cx, |dialog, window, cx| {
        dialog.open(lower_model, window, cx)
    });
    support::draw(cx);
    let top_model = Dialog::new("Top", "Top text", "Close top");
    top.update_in(cx, |dialog, window, cx| {
        dialog.open(top_model, window, cx);
        dialog.set_busy(true, window, cx);
    });
    support::draw(cx);
    assert_eq!(stack_len(&state, cx), 2);
    assert!(!escape_free(&state, cx));
    root.update_in(cx, |harness, _window, _cx| {
        harness.top = None;
    });
    drop(top);
    support::draw(cx);
    assert_eq!(stack_len(&state, cx), 1);
    assert!(lower.read_with(cx, |dialog, _| dialog.is_open()));
    cx.update(|window, cx| window.focus_next(cx));
    support::draw(cx);
    support::press(cx, "escape");
    support::draw(cx);
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Cancelled));
    assert!(!lower.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(state.read_with(cx, |state, _| state.is_empty()));
    assert!(cx.update(|window, _| background.is_focused(window)));
    assert!(escape_free(&state, cx));
}
