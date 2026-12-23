mod support;

use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, Entity, FocusHandle, Modifiers, TestAppContext, VisualTestContext, Window,
    div, point, px,
};
use raktar_app::menu::{Menu, MenuEntry, MenuEvent, MenuView};

fn entries() -> Vec<MenuEntry> {
    vec![
        MenuEntry::new("Rename"),
        MenuEntry::new("Archive").disabled(),
        MenuEntry::new("Delete").destructive(),
    ]
}

#[test]
fn menu_moves_over_disabled_entries_and_selects_enabled_ones() {
    let menu = Menu::new(entries());
    assert!(menu.entries().last().is_some_and(|entry| entry.destructive));
    let menu = menu.move_down();
    let menu = menu.move_down();
    assert_eq!((menu.active_index(), menu.activate()), (Some(2), Some(2)));
    assert_eq!((menu.select_at(1), menu.select_at(2)), (None, Some(2)));
    let menu = menu.move_up();
    let up = (
        menu.active_index(),
        menu.move_up().active_index(),
        Menu::new(entries()).move_up().active_index(),
    );
    assert_eq!(up, (Some(0), Some(0), Some(2)));
}

#[test]
fn a25_menu_empty_and_all_disabled_entries_are_safe() {
    let empty = || Menu::new(Vec::new());
    assert_eq!(
        (
            empty().move_down().active_index(),
            empty().move_up().active_index(),
            empty().activate(),
            empty().select_at(0),
        ),
        (None, None, None, None)
    );
    let disabled_entries = || {
        vec![
            MenuEntry::new("One").disabled(),
            MenuEntry::new("Two").disabled(),
        ]
    };
    let disabled = Menu::new(disabled_entries());
    assert_eq!(disabled.select_at(0), None);
    assert_eq!(disabled.move_down().active_index(), None);
    assert_eq!(Menu::new(disabled_entries()).move_up().active_index(), None);
}

#[gpui::test]
fn a25_menu_view_uses_keys_closes_on_escape_and_outside_press(cx: &mut TestAppContext) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let (menu, cx) = cx.add_window_view(move |_window, cx| MenuView::new(cx, parts));
    let mut events = cx.events::<MenuEvent, MenuView>(&menu);
    menu.update_in(cx, |menu, window, cx| menu.open(entries(), window, cx));
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"Menu\"") && tree.contains("\"label\": \"Rename\""));
    assert!(tree.contains("\"description\": \"Disabled\""));
    cx.simulate_keystrokes("down down enter");
    assert_eq!(events.try_recv().ok(), Some(MenuEvent::Selected(2)));
    assert!(!menu.read_with(cx, |menu, _| menu.is_open()));
    menu.update_in(cx, |menu, window, cx| menu.open(entries(), window, cx));
    support::draw(cx);
    cx.simulate_click(point(px(1000.), px(500.)), Modifiers::none());
    assert_eq!(events.try_recv().ok(), Some(MenuEvent::Dismissed));
    menu.update_in(cx, |menu, window, cx| menu.open(entries(), window, cx));
    cx.simulate_keystrokes("escape");
    assert_eq!(events.try_recv().ok(), Some(MenuEvent::Dismissed));
    assert!(!menu.read_with(cx, |menu, _| menu.is_open()));
    assert!(state.read_with(cx, |state, _| state.is_empty()));
}

#[gpui::test]
fn a25_menu_view_empty_and_all_disabled_lists_are_safe(cx: &mut TestAppContext) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let (menu, cx) = cx.add_window_view(move |_window, cx| MenuView::new(cx, parts));
    let mut events = cx.events::<MenuEvent, MenuView>(&menu);
    menu.update_in(cx, |menu, window, cx| menu.open(Vec::new(), window, cx));
    support::draw(cx);
    cx.simulate_keystrokes("down up enter");
    assert!(events.try_recv().is_err());
    assert!(menu.read_with(cx, |menu, _| menu.is_open()));
    cx.simulate_keystrokes("escape");
    assert_eq!(events.try_recv().ok(), Some(MenuEvent::Dismissed));
    let all_disabled = vec![
        MenuEntry::new("One").disabled(),
        MenuEntry::new("Two").disabled(),
    ];
    menu.update_in(cx, |menu, window, cx| menu.open(all_disabled, window, cx));
    support::draw(cx);
    cx.simulate_keystrokes("down up enter");
    assert!(events.try_recv().is_err());
    assert!(menu.read_with(cx, |menu, _| menu.is_open()));
    cx.simulate_keystrokes("escape");
    assert_eq!(events.try_recv().ok(), Some(MenuEvent::Dismissed));
}

struct OpenerHarness {
    menu: Entity<MenuView>,
    opener: FocusHandle,
}

impl Render for OpenerHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(
                div().absolute().top(px(500.)).left(px(600.)).child(
                    div()
                        .id("opener")
                        .debug_selector(|| "opener".to_string())
                        .track_focus(&self.opener)
                        .on_click(_cx.listener(|this, _: &ClickEvent, window, cx| {
                            let menu = this.menu.clone();
                            menu.update(cx, |menu, cx| menu.open(entries(), window, cx));
                        }))
                        .child("Open"),
                ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(10.))
                    .left(px(10.))
                    .child(self.menu.clone()),
            )
    }
}

fn opener_fixture(cx: &mut TestAppContext) -> (Entity<MenuView>, &mut VisualTestContext) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let menu = cx.update(move |cx| cx.new(move |cx| MenuView::new(cx, parts)));
    let opener = cx.update(|cx| cx.focus_handle());
    let menu_for_window = menu.clone();
    let (_, window) = cx.add_window_view(move |_window, _cx| OpenerHarness {
        menu: menu_for_window,
        opener,
    });
    (menu, window)
}

#[gpui::test]
fn a25_menu_outside_press_on_opener_does_not_reopen(cx: &mut TestAppContext) {
    let (menu, cx) = opener_fixture(cx);
    support::activate(cx);
    let mut events = cx.events::<MenuEvent, MenuView>(&menu);
    support::draw(cx);
    let bounds = cx.debug_bounds("opener").expect("opener");
    cx.simulate_click(bounds.center(), Modifiers::none());
    support::draw(cx);
    assert!(menu.read_with(cx, |menu, _| menu.is_open()));
    cx.simulate_click(bounds.center(), Modifiers::none());
    support::draw(cx);
    assert!(!menu.read_with(cx, |menu, _| menu.is_open()));
    assert_eq!(events.try_recv().ok(), Some(MenuEvent::Dismissed));
    cx.simulate_click(bounds.center(), Modifiers::none());
    support::draw(cx);
    assert!(menu.read_with(cx, |menu, _| menu.is_open()));
}

struct FocusHarness {
    menu: Entity<MenuView>,
    first: FocusHandle,
    second: FocusHandle,
}

impl Render for FocusHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(div().id("first").track_focus(&self.first))
            .child(div().id("second").track_focus(&self.second))
            .child(
                div()
                    .absolute()
                    .top(px(10.))
                    .left(px(10.))
                    .child(self.menu.clone()),
            )
    }
}

fn focus_fixture(
    cx: &mut TestAppContext,
) -> (
    Entity<MenuView>,
    FocusHandle,
    FocusHandle,
    &mut VisualTestContext,
) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let menu = cx.update(move |cx| cx.new(move |cx| MenuView::new(cx, parts)));
    let first = cx.update(|cx| cx.focus_handle());
    let second = cx.update(|cx| cx.focus_handle());
    let menu_for_window = menu.clone();
    let first_for_window = first.clone();
    let second_for_window = second.clone();
    let (_, window) = cx.add_window_view(move |_window, _cx| FocusHarness {
        menu: menu_for_window,
        first: first_for_window,
        second: second_for_window,
    });
    (menu, first, second, window)
}

#[gpui::test]
fn a25_menu_second_open_keeps_first_focus_return(cx: &mut TestAppContext) {
    let (menu, first, second, cx) = focus_fixture(cx);
    support::activate(cx);
    cx.update(|window, cx| window.focus(&first, cx));
    support::draw(cx);
    menu.update_in(cx, |menu, window, cx| menu.open(entries(), window, cx));
    support::draw(cx);
    menu.update_in(cx, |menu, window, cx| menu.open(entries(), window, cx));
    support::draw(cx);
    cx.update(|window, cx| window.focus(&second, cx));
    support::draw(cx);
    menu.update_in(cx, |menu, window, cx| menu.open(entries(), window, cx));
    support::draw(cx);
    support::press(cx, "escape");
    support::draw(cx);
    assert!(!menu.read_with(cx, |menu, _| menu.is_open()));
    assert!(cx.update(|window, _| first.is_focused(window)));
}
