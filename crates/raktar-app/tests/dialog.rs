mod support;

use gpui::prelude::*;
use gpui::{
    Context, Entity, FocusHandle, KeyDownEvent, Modifiers, TestAppContext, VisualTestContext,
    Window, div,
};
use raktar_app::dialog::{Dialog, DialogEvent, DialogView};
use raktar_app::shared_texts::DIALOG_BUSY_LABEL;
use std::cell::Cell;
use std::rc::Rc;

struct Harness {
    dialog: Entity<DialogView>,
    background: FocusHandle,
    other: FocusHandle,
    escapes: Rc<Cell<usize>>,
}

impl Render for Harness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let escapes = self.escapes.clone();
        div()
            .size_full()
            .relative()
            .on_key_down(move |_: &KeyDownEvent, _window, _cx| escapes.set(escapes.get() + 1))
            .child(div().id("background").track_focus(&self.background))
            .child(div().id("other").track_focus(&self.other))
            .child(self.dialog.clone())
    }
}

type Fixture = (
    Entity<DialogView>,
    FocusHandle,
    FocusHandle,
    Rc<Cell<usize>>,
);

fn setup(cx: &mut TestAppContext) -> (Fixture, &mut VisualTestContext) {
    let parts = support::open_parts(cx);
    let dialog = cx.update(move |cx| cx.new(move |cx| DialogView::new(cx, parts)));
    let background = cx.update(|cx| cx.focus_handle());
    let other = cx.update(|cx| cx.focus_handle());
    let escapes = Rc::new(Cell::new(0));
    let (_, window) = cx.add_window_view(|_window, _cx| Harness {
        dialog: dialog.clone(),
        background: background.clone(),
        other: other.clone(),
        escapes: escapes.clone(),
    });
    window.update(|window, cx| window.focus(&background, cx));
    ((dialog, background, other, escapes), window)
}

fn open_dialog(dialog: &Entity<DialogView>, cx: &mut VisualTestContext) {
    let mut model = Dialog::new("Delete thread", "This clears history.", "Delete");
    model.destructive = true;
    dialog.update_in(cx, |dialog, window, cx| dialog.open(model, window, cx));
    support::draw(cx);
}

#[test]
fn dialog_model_busy_marks_and_escape_rules() {
    let mut dialog = Dialog::new("Delete thread", "This clears history.", "Delete");
    dialog.destructive = true;
    assert!(dialog.destructive && dialog.escape_closes());
    assert_eq!(dialog.visible_confirm_label(), "Delete");
    let busy = dialog.with_busy(true);
    assert!(busy.busy && !busy.escape_closes());
    assert_eq!(busy.visible_confirm_label(), DIALOG_BUSY_LABEL);
    assert!(busy.with_busy(false).escape_closes());
}

#[test]
fn b187_dialog_model_confirm_emits_once_until_reset() {
    let dialog = Dialog::new("Delete thread", "This clears history.", "Delete");
    let (dialog, first) = dialog.confirm_once();
    assert!(first);
    let (dialog, second) = dialog.confirm_once();
    assert!(!second);
    let (dialog, busy) = dialog.with_busy(true).confirm_once();
    assert!(!busy);
    let (dialog, after_busy) = dialog.with_busy(false).confirm_once();
    assert!(after_busy);
    let (_dialog, reopened) = dialog.reset_confirm().confirm_once();
    assert!(reopened);
}

#[gpui::test]
fn a25_dialog_escape_cancels_closes_and_restores_focus(cx: &mut TestAppContext) {
    let ((dialog, background, _other, escapes), cx) = setup(cx);
    support::activate(cx);
    let mut events = cx.events::<DialogEvent, DialogView>(&dialog);
    open_dialog(&dialog, cx);
    assert!(!cx.update(|window, _| background.is_focused(window)));
    let tree = support::a11y_tree(cx);
    assert!(tree.contains("\"role\": \"Dialog\"") && tree.contains("\"role\": \"Button\""));
    cx.simulate_keystrokes("escape");
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Cancelled));
    assert!(!dialog.read_with(cx, |dialog, _| dialog.is_open()) && escapes.get() == 0);
    assert!(cx.update(|window, _| background.is_focused(window)));
    cx.simulate_keystrokes("escape");
    assert_eq!(escapes.get(), 1);
}

#[gpui::test]
fn a25_dialog_shift_escape_stays_open_and_goes_on(cx: &mut TestAppContext) {
    let ((dialog, _background, _other, escapes), cx) = setup(cx);
    support::activate(cx);
    let mut events = cx.events::<DialogEvent, DialogView>(&dialog);
    open_dialog(&dialog, cx);
    cx.simulate_keystrokes("shift-escape");
    assert!(dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(events.try_recv().is_err());
    assert_eq!(escapes.get(), 1);
}

#[gpui::test]
fn b187_second_open_keeps_first_focus_return(cx: &mut TestAppContext) {
    let ((dialog, background, other, _escapes), cx) = setup(cx);
    support::activate(cx);
    open_dialog(&dialog, cx);
    open_dialog(&dialog, cx);
    cx.update(|window, cx| window.focus(&other, cx));
    support::draw(cx);
    open_dialog(&dialog, cx);
    support::press(cx, "escape");
    support::draw(cx);
    assert!(!dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(cx.update(|window, _| background.is_focused(window)));
}

#[gpui::test]
fn b187_confirm_emits_once_until_owner_resets_or_reopens(cx: &mut TestAppContext) {
    let ((dialog, _background, _other, _escapes), cx) = setup(cx);
    support::activate(cx);
    let mut events = cx.events::<DialogEvent, DialogView>(&dialog);
    open_dialog(&dialog, cx);
    let confirm = cx.debug_bounds("dialog-confirm").expect("confirm");
    cx.simulate_click(confirm.center(), Modifiers::none());
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Confirmed));
    cx.simulate_click(confirm.center(), Modifiers::none());
    assert!(events.try_recv().is_err());
    dialog.update_in(cx, |dialog, window, cx| dialog.set_busy(false, window, cx));
    support::draw(cx);
    cx.simulate_click(confirm.center(), Modifiers::none());
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Confirmed));
    dialog.update_in(cx, |dialog, window, cx| dialog.close(window, cx));
    open_dialog(&dialog, cx);
    let confirm = cx.debug_bounds("dialog-confirm").expect("confirm");
    cx.simulate_click(confirm.center(), Modifiers::none());
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Confirmed));
}

#[gpui::test]
fn b187_a25_busy_dialog_disables_controls_keeps_open_and_traps_focus(cx: &mut TestAppContext) {
    let ((dialog, background, _other, escapes), cx) = setup(cx);
    support::activate(cx);
    let mut events = cx.events::<DialogEvent, DialogView>(&dialog);
    open_dialog(&dialog, cx);
    dialog.update_in(cx, |dialog, window, cx| dialog.set_busy(true, window, cx));
    let tree = support::a11y_tree(cx);
    assert!(tree.contains(&format!("\"label\": \"{DIALOG_BUSY_LABEL}\"")));
    assert!(tree.contains("\"description\": \"Disabled\""));
    let confirm = cx.debug_bounds("dialog-confirm").expect("confirm");
    cx.simulate_click(confirm.center(), Modifiers::none());
    assert!(events.try_recv().is_err());
    cx.simulate_keystrokes("escape");
    assert!(dialog.read_with(cx, |dialog, _| dialog.is_open()));
    assert!(events.try_recv().is_err());
    assert_eq!(escapes.get(), 0);
    cx.simulate_keystrokes("tab");
    assert!(!cx.update(|window, _| background.is_focused(window)));
    dialog.update_in(cx, |dialog, window, cx| dialog.set_busy(false, window, cx));
    support::draw(cx);
    support::press(cx, "tab");
    support::press(cx, "tab");
    support::draw(cx);
    support::press(cx, "enter");
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Confirmed));
    assert!(!cx.update(|window, _| background.is_focused(window)));
    dialog.update_in(cx, |dialog, window, cx| dialog.close(window, cx));
    assert!(cx.update(|window, _| background.is_focused(window)));
    open_dialog(&dialog, cx);
    let cancel = cx.debug_bounds("dialog-cancel").expect("cancel");
    cx.simulate_click(cancel.center(), Modifiers::none());
    assert_eq!(events.try_recv().ok(), Some(DialogEvent::Cancelled));
    assert!(!dialog.read_with(cx, |dialog, _| dialog.is_open()));
}
