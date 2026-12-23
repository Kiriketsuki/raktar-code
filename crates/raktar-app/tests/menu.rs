mod support;
use gpui::{Modifiers, TestAppContext, point, px};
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
#[gpui::test]
fn a25_menu_view_uses_keys_closes_on_escape_and_outside_press(cx: &mut TestAppContext) {
    let (menu, cx) = cx.add_window_view(|_window, cx| MenuView::new(cx));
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
}
