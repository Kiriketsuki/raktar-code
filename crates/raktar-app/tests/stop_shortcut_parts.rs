mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, TestAppContext, VisualTestContext, Window, div,
};
use raktar_app::dialog::{Dialog, DialogView};
use raktar_app::menu::{MenuEntry, MenuView};
use raktar_app::picker_list::{PickerEntry, PickerListView};
use raktar_app::{OpenPartsState, escape_is_free};

struct Harness {
    menu: Entity<MenuView>,
    list: Entity<PickerListView>,
    dialog: Entity<DialogView>,
    background: FocusHandle,
    state: Entity<OpenPartsState>,
    stops: Rc<Cell<usize>>,
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.clone();
        let stops = self.stops.clone();
        div()
            .size_full()
            .relative()
            .on_key_down(move |event: &KeyDownEvent, _window, cx| {
                let plain = event.keystroke.key.as_str() == "escape"
                    && !event.keystroke.modifiers.modified();
                if plain && escape_is_free(&state, event.is_held, cx) {
                    stops.set(stops.get() + 1);
                }
            })
            .child(div().id("background").track_focus(&self.background))
            .child(self.menu.clone())
            .child(self.list.clone())
            .child(self.dialog.clone())
    }
}

struct Fixture {
    menu: Entity<MenuView>,
    list: Entity<PickerListView>,
    dialog: Entity<DialogView>,
    background: FocusHandle,
    state: Entity<OpenPartsState>,
    stops: Rc<Cell<usize>>,
}

fn setup(cx: &mut TestAppContext) -> (Fixture, &mut VisualTestContext) {
    let state = support::open_parts(cx);
    let menu_parts = state.clone();
    let list_parts = state.clone();
    let dialog_parts = state.clone();
    let menu = cx.update(move |cx| cx.new(move |cx| MenuView::new(cx, menu_parts)));
    let list = cx.update(move |cx| cx.new(move |cx| PickerListView::new(cx, list_parts)));
    let dialog = cx.update(move |cx| cx.new(move |cx| DialogView::new(cx, dialog_parts)));
    let background = cx.update(|cx| cx.focus_handle());
    let stops = Rc::new(Cell::new(0));
    let menu_for_window = menu.clone();
    let list_for_window = list.clone();
    let dialog_for_window = dialog.clone();
    let state_for_window = state.clone();
    let background_for_window = background.clone();
    let stops_for_window = stops.clone();
    let (_, window) = cx.add_window_view(move |_window, _cx| Harness {
        menu: menu_for_window,
        list: list_for_window,
        dialog: dialog_for_window,
        background: background_for_window,
        state: state_for_window,
        stops: stops_for_window,
    });
    support::activate(window);
    (
        Fixture {
            menu,
            list,
            dialog,
            background,
            state,
            stops,
        },
        window,
    )
}

fn focus_background(fixture: &Fixture, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.focus(&fixture.background, cx));
    support::draw(cx);
}

fn open_menu(menu: &Entity<MenuView>, cx: &mut VisualTestContext) {
    menu.update_in(cx, |menu, window, cx| {
        menu.open(vec![MenuEntry::new("Rename")], window, cx);
    });
    support::draw(cx);
}

fn open_list(list: &Entity<PickerListView>, cx: &mut VisualTestContext) {
    list.update_in(cx, |list, window, cx| {
        list.open(vec![PickerEntry::new("Local")], Some(0), window, cx);
    });
    support::draw(cx);
}

fn open_dialog(dialog: &Entity<DialogView>, cx: &mut VisualTestContext) {
    dialog.update_in(cx, |dialog, window, cx| {
        dialog.open(
            Dialog::new("Delete thread", "This clears history.", "Delete"),
            window,
            cx,
        );
    });
    support::draw(cx);
}

fn press_escape(cx: &mut VisualTestContext) {
    support::press(cx, "escape");
    support::draw(cx);
}

#[gpui::test]
fn a25_a18_menu_list_dialog_escape_closes_part_and_never_stops(cx: &mut TestAppContext) {
    let (fixture, visual) = setup(cx);
    focus_background(&fixture, visual);
    open_menu(&fixture.menu, visual);
    press_escape(visual);
    assert!(!fixture.menu.read_with(visual, |menu, _| menu.is_open()));
    assert_eq!(fixture.stops.get(), 0);
    focus_background(&fixture, visual);
    open_list(&fixture.list, visual);
    press_escape(visual);
    assert!(!fixture.list.read_with(visual, |list, _| list.is_open()));
    assert_eq!(fixture.stops.get(), 0);
    focus_background(&fixture, visual);
    open_dialog(&fixture.dialog, visual);
    press_escape(visual);
    assert!(
        !fixture
            .dialog
            .read_with(visual, |dialog, _| dialog.is_open())
    );
    assert_eq!(fixture.stops.get(), 0);
    assert!(fixture.state.read_with(visual, |state, _| state.is_empty()));
    focus_background(&fixture, visual);
    press_escape(visual);
    assert_eq!(fixture.stops.get(), 1);
}
