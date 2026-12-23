mod support;

use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, Entity, FocusHandle, Modifiers, TestAppContext, VisualTestContext, Window,
    div, point, px,
};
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

#[test]
fn a25_picker_list_empty_and_all_disabled_entries_are_safe() {
    let empty = || PickerList::new(Vec::new(), None);
    assert_eq!(
        (
            empty().move_down().selected(),
            empty().move_up().selected(),
            empty().select(),
            empty().select_at(0),
        ),
        (None, None, None, None)
    );
    let disabled_entries = || {
        vec![
            PickerEntry::new("One").disabled(),
            PickerEntry::new("Two").disabled(),
        ]
    };
    let disabled = PickerList::new(disabled_entries(), Some(0));
    assert_eq!(disabled.selected(), None);
    assert_eq!(disabled.select_at(0), None);
    assert_eq!(disabled.move_down().selected(), None);
    assert_eq!(
        PickerList::new(disabled_entries(), None)
            .move_up()
            .selected(),
        None
    );
}

#[gpui::test]
fn a25_picker_list_view_uses_keys_clicks_and_closes(cx: &mut TestAppContext) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let (view, cx) = cx.add_window_view(move |_window, cx| PickerListView::new(cx, parts));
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
    view.update_in(cx, |view, window, cx| {
        view.open(entries(), Some(0), window, cx)
    });
    support::draw(cx);
    cx.simulate_click(point(px(1000.), px(500.)), Modifiers::none());
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Dismissed));
    assert!(state.read_with(cx, |state, _| state.is_empty()));
}

#[gpui::test]
fn a25_picker_list_view_empty_lists_are_safe(cx: &mut TestAppContext) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let (view, cx) = cx.add_window_view(move |_window, cx| PickerListView::new(cx, parts));
    let mut events = cx.events::<PickerEvent, PickerListView>(&view);
    view.update_in(cx, |view, window, cx| {
        view.open(Vec::new(), None, window, cx)
    });
    support::draw(cx);
    cx.simulate_keystrokes("down up enter");
    assert!(events.try_recv().is_err());
    assert!(view.read_with(cx, |view, _| view.is_open()));
    cx.simulate_keystrokes("escape");
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Dismissed));
    let all_disabled = vec![
        PickerEntry::new("One").disabled(),
        PickerEntry::new("Two").disabled(),
    ];
    view.update_in(cx, |view, window, cx| {
        view.open(all_disabled, None, window, cx)
    });
    support::draw(cx);
    cx.simulate_keystrokes("down up enter");
    assert!(events.try_recv().is_err());
    assert!(view.read_with(cx, |view, _| view.is_open()));
    cx.simulate_keystrokes("escape");
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Dismissed));
}

struct OpenerHarness {
    list: Entity<PickerListView>,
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
                            let list = this.list.clone();
                            list.update(cx, |list, cx| list.open(entries(), Some(0), window, cx));
                        }))
                        .child("Open"),
                ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(10.))
                    .left(px(10.))
                    .child(self.list.clone()),
            )
    }
}

fn opener_fixture(cx: &mut TestAppContext) -> (Entity<PickerListView>, &mut VisualTestContext) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let list = cx.update(move |cx| cx.new(move |cx| PickerListView::new(cx, parts)));
    let opener = cx.update(|cx| cx.focus_handle());
    let list_for_window = list.clone();
    let (_, window) = cx.add_window_view(move |_window, _cx| OpenerHarness {
        list: list_for_window,
        opener,
    });
    (list, window)
}

#[gpui::test]
fn a25_picker_list_outside_press_on_opener_does_not_reopen(cx: &mut TestAppContext) {
    let (list, cx) = opener_fixture(cx);
    support::activate(cx);
    let mut events = cx.events::<PickerEvent, PickerListView>(&list);
    support::draw(cx);
    let bounds = cx.debug_bounds("opener").expect("opener");
    cx.simulate_click(bounds.center(), Modifiers::none());
    support::draw(cx);
    assert!(list.read_with(cx, |list, _| list.is_open()));
    cx.simulate_click(bounds.center(), Modifiers::none());
    support::draw(cx);
    assert!(!list.read_with(cx, |list, _| list.is_open()));
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Dismissed));
    cx.simulate_click(bounds.center(), Modifiers::none());
    support::draw(cx);
    assert!(list.read_with(cx, |list, _| list.is_open()));
}

struct FocusHarness {
    list: Entity<PickerListView>,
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
                    .child(self.list.clone()),
            )
    }
}

fn focus_fixture(
    cx: &mut TestAppContext,
) -> (
    Entity<PickerListView>,
    FocusHandle,
    FocusHandle,
    &mut VisualTestContext,
) {
    let state = support::open_parts(cx);
    let parts = state.clone();
    let list = cx.update(move |cx| cx.new(move |cx| PickerListView::new(cx, parts)));
    let first = cx.update(|cx| cx.focus_handle());
    let second = cx.update(|cx| cx.focus_handle());
    let list_for_window = list.clone();
    let first_for_window = first.clone();
    let second_for_window = second.clone();
    let (_, window) = cx.add_window_view(move |_window, _cx| FocusHarness {
        list: list_for_window,
        first: first_for_window,
        second: second_for_window,
    });
    (list, first, second, window)
}

#[gpui::test]
fn a25_picker_list_second_open_keeps_first_focus_return(cx: &mut TestAppContext) {
    let (list, first, second, cx) = focus_fixture(cx);
    support::activate(cx);
    cx.update(|window, cx| window.focus(&first, cx));
    support::draw(cx);
    list.update_in(cx, |list, window, cx| {
        list.open(entries(), Some(0), window, cx)
    });
    support::draw(cx);
    list.update_in(cx, |list, window, cx| {
        list.open(entries(), Some(0), window, cx)
    });
    support::draw(cx);
    cx.update(|window, cx| window.focus(&second, cx));
    support::draw(cx);
    list.update_in(cx, |list, window, cx| {
        list.open(entries(), Some(0), window, cx)
    });
    support::draw(cx);
    support::press(cx, "escape");
    support::draw(cx);
    assert!(!list.read_with(cx, |list, _| list.is_open()));
    assert!(cx.update(|window, _| first.is_focused(window)));
}
