mod support;

use gpui::prelude::*;
use gpui::{
    Context, Entity, KeyDownEvent, ScrollHandle, TestAppContext, VisualTestContext, Window, div, px,
};
use raktar_app::OpenPartsState;
use raktar_app::picker_list::{PickerEntry, PickerEvent, PickerListView};
use raktar_app::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use raktar_app::text_field::{Position, TextConfig, TextFieldProps, TextFieldView, TextModel};

struct PageHarness {
    scroll: ScrollHandle,
    bar: Entity<ScrollBarView>,
    list: Entity<PickerListView>,
    single_line: Entity<TextFieldView>,
    multi_line: Entity<TextFieldView>,
}

impl PageHarness {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        let bar = ScrollBarView::spawn(
            ScrollSource::Handle(scroll.clone()),
            "scroll-bar-keys-test",
            cx.entity_id(),
            cx,
        );
        let open_parts = cx.new(|_| OpenPartsState::new());
        let list = cx.new(|cx| PickerListView::new(cx, open_parts.clone()));
        let single_line = cx.new(|cx| {
            TextFieldView::new(
                window,
                cx,
                open_parts.clone(),
                TextModel::new(TextConfig::single_line()).set_value("alpha beta", 0),
                TextFieldProps::new("Single line"),
            )
        });
        let multi_line = cx.new(|cx| {
            TextFieldView::new(
                window,
                cx,
                open_parts,
                TextModel::new(TextConfig::multi_line())
                    .set_value("line one\nline two\nline three", 0),
                TextFieldProps::new("Multi line"),
            )
        });
        Self {
            scroll,
            bar,
            list,
            single_line,
            multi_line,
        }
    }
}

impl Render for PageHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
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
                    .child(
                        div()
                            .w_full()
                            .h(px(10_000.0))
                            .flex()
                            .flex_col()
                            .child(self.single_line.clone())
                            .child(self.multi_line.clone()),
                    ),
            )
            .child(self.bar.clone())
            .child(div().absolute().top_0().left_0().child(self.list.clone()))
    }
}

fn open_page(cx: &mut TestAppContext) -> (Entity<PageHarness>, &mut VisualTestContext) {
    let (view, visual) = cx.add_window_view(PageHarness::new);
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

fn page_offset(
    view: &Entity<PageHarness>,
    visual: &VisualTestContext,
) -> gpui::Point<gpui::Pixels> {
    view.read_with(visual, |view, _| view.scroll.offset())
}

fn field_cursor(field: &Entity<TextFieldView>, visual: &VisualTestContext) -> Position {
    field.read_with(visual, |field, _| field.cursor())
}

#[gpui::test]
fn b67_single_line_text_field_pages_scroll_and_field_keeps_its_keys(cx: &mut TestAppContext) {
    let (view, visual) = open_page(cx);
    let field = view.read_with(visual, |view, _| view.single_line.clone());
    field.update_in(visual, |field, window, cx| field.focus(window, cx));
    support::draw(visual);
    let start = page_offset(&view, visual);
    assert_eq!(field_cursor(&field, visual), Position::new(0, 10));
    support::press(visual, "home");
    support::draw(visual);
    assert_eq!(field_cursor(&field, visual), Position::new(0, 0));
    assert_eq!(page_offset(&view, visual), start);
    for key in ["end", "up", "down"] {
        support::press(visual, key);
    }
    support::draw(visual);
    assert_eq!(field_cursor(&field, visual), Position::new(0, 10));
    assert_eq!(page_offset(&view, visual), start);
    support::press(visual, "pagedown");
    support::draw(visual);
    let after_down = page_offset(&view, visual);
    assert!(
        after_down.y < start.y,
        "pagedown {:?} start {:?}",
        after_down,
        start
    );
    support::press(visual, "pageup");
    support::draw(visual);
    let after_up = page_offset(&view, visual);
    assert!(
        after_up.y > after_down.y,
        "pageup {:?} down {:?}",
        after_up,
        after_down
    );
}

#[gpui::test]
fn b67_multi_line_text_field_keeps_all_scroll_keys(cx: &mut TestAppContext) {
    let (view, visual) = open_page(cx);
    let field = view.read_with(visual, |view, _| view.multi_line.clone());
    field.update_in(visual, |field, window, cx| field.focus(window, cx));
    support::draw(visual);
    let start = page_offset(&view, visual);
    assert_eq!(field_cursor(&field, visual), Position::new(2, 10));
    support::press(visual, "up");
    support::draw(visual);
    assert_eq!(field_cursor(&field, visual).line, 1);
    support::press(visual, "down");
    support::press(visual, "home");
    support::draw(visual);
    assert_eq!(field_cursor(&field, visual), Position::new(2, 0));
    for key in ["end", "pagedown", "pageup"] {
        support::press(visual, key);
    }
    support::draw(visual);
    assert_eq!(field_cursor(&field, visual), Position::new(2, 10));
    assert_eq!(page_offset(&view, visual), start);
}
