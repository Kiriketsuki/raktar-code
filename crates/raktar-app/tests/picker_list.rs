mod support;
use gpui::{Modifiers, TestAppContext};
use raktar_app::picker_list::{PickerEntry, PickerEvent, PickerList, PickerListView};
fn entries() -> Vec<PickerEntry> {
    vec![
        PickerEntry::new("Local"),
        PickerEntry::new("Away").disabled(),
        PickerEntry::new("Remote"),
    ]
}
#[test]
fn picker_list_starts_selected_and_moves_over_disabled_entries() {
    let list = PickerList::new(entries(), Some(0));
    assert_eq!(list.selected(), Some(0));
    let list = list.move_down();
    assert_eq!(list.selected(), Some(2));
    assert_eq!(
        (list.select(), list.select_at(1), list.select_at(2)),
        (Some(2), None, Some(2))
    );
    let list = list.move_up();
    let empty = PickerList::new(entries(), None).move_up().selected();
    assert_eq!(
        (
            list.selected(),
            list.move_up().selected(),
            PickerList::new(entries(), Some(1)).selected(),
            empty
        ),
        (Some(0), Some(0), None, Some(2))
    );
}
#[gpui::test]
fn a25_picker_list_view_uses_keys_clicks_and_closes_on_escape(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_window, cx| PickerListView::new(cx));
    let mut events = cx.events::<PickerEvent, PickerListView>(&view);
    view.update_in(cx, |view, window, cx| {
        view.open(entries(), Some(0), window, cx)
    });
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"ListBox\"") && tree.contains("\"role\": \"ListBoxOption\""));
    assert!(tree.contains("\"label\": \"Remote\""));
    cx.simulate_keystrokes("down enter");
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Selected(2)));
    view.update_in(cx, |view, window, cx| {
        view.open(entries(), None, window, cx)
    });
    support::draw(cx);
    let bounds = cx.debug_bounds("picker-entry-0").expect("entry bounds");
    cx.simulate_click(bounds.center(), Modifiers::none());
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Selected(0)));
    view.update_in(cx, |view, window, cx| {
        view.open(entries(), Some(0), window, cx)
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Dismissed));
    assert!(!view.read_with(cx, |view, _| view.is_open()));
}
