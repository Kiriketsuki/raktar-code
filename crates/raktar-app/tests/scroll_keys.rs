mod support;

use gpui::prelude::*;
use gpui::{
    Context, Entity, KeyDownEvent, ScrollHandle, TestAppContext, VisualTestContext, div, px,
};
use raktar_app::OpenPartsState;
use raktar_app::picker_list::{PickerEntry, PickerEvent, PickerListView};
use raktar_app::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};

struct PageHarness {
    scroll: ScrollHandle,
    bar: Entity<ScrollBarView>,
    list: Entity<PickerListView>,
}

impl PageHarness {
    fn new(cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        let bar = ScrollBarView::spawn(
            ScrollSource::Handle(scroll.clone()),
            "scroll-bar-keys-test",
            cx.entity_id(),
            cx,
        );
        let open_parts = cx.new(|_| OpenPartsState::new());
        let list = cx.new(|cx| PickerListView::new(cx, open_parts));
        Self { scroll, bar, list }
    }
}

impl Render for PageHarness {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        let source = ScrollSource::Handle(self.scroll.clone());
        let bar = self.bar.clone();
        div()
            .id("scroll-keys-page")
            .relative()
            .size_full()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if handle_scroll_key(&source, &bar, event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .id("scroll-keys-content")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().w_full().h(px(10_000.0))),
            )
            .child(self.bar.clone())
            .child(div().absolute().top_0().left_0().child(self.list.clone()))
    }
}

fn open_page(cx: &mut TestAppContext) -> (Entity<PageHarness>, &mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(|_, cx| PageHarness::new(cx));
    visual.update(|window, _| window.activate_window());
    support::draw(visual);
    (view, visual)
}

fn entries() -> Vec<PickerEntry> {
    vec![
        PickerEntry::new("One"),
        PickerEntry::new("Two"),
        PickerEntry::new("Three"),
    ]
}

#[gpui::test]
fn b67_open_list_keeps_its_keys_on_a_scrolling_page(cx: &mut TestAppContext) {
    let (view, visual) = open_page(cx);
    let list = view.read_with(visual, |view, _| view.list.clone());
    let mut events = visual.events::<PickerEvent, PickerListView>(&list);
    list.update_in(visual, |list, window, cx| {
        list.open(entries(), Some(0), window, cx);
    });
    support::draw(visual);
    let start = view.read_with(visual, |view, _| view.scroll.offset());
    support::press(visual, "down");
    support::press(visual, "enter");
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Selected(1)));
    list.update_in(visual, |list, window, cx| {
        list.open(entries(), Some(1), window, cx);
    });
    support::draw(visual);
    support::press(visual, "up");
    support::press(visual, "enter");
    assert_eq!(events.try_recv().ok(), Some(PickerEvent::Selected(0)));
    list.update_in(visual, |list, window, cx| {
        list.open(entries(), Some(0), window, cx);
    });
    support::draw(visual);
    for key in ["home", "end", "pagedown"] {
        support::press(visual, key);
    }
    support::draw(visual);
    assert_eq!(
        view.read_with(visual, |view, _| view.scroll.offset()),
        start
    );
}
