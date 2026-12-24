mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, Entity, EntityInputHandler, FocusHandle, Hsla, Modifiers, MouseButton,
    Role, TestAppContext, VisualTestContext, Window, div, px, rgb,
};
use raktar_app::OpenPartsState;
use raktar_app::control_look::{
    ControlLook, apply_control_look, control_focus_handle, focus_mark_visible,
    focus_origin_watcher, handle_window_tab, install_focus_origin, sync_focus_origin,
    tracked_window_focus_count, window_focus_origin,
};
use raktar_app::control_look_rule::{ControlKind, FocusOrigin};
use raktar_app::dialog::{Dialog, DialogView};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::error_window::ErrorDialog;
use raktar_app::shared_texts::DISABLED_DESCRIPTION;
use raktar_app::text_field::{TextConfig, TextFieldProps, TextFieldView, TextModel};
use raktar_app::theme::{DARK_PALETTE, LIGHT_PALETTE, Palette, Theme};

const PLACE_TOLERANCE: f32 = 1.0;

struct ControlLookHarness {
    root_focus: FocusHandle,
    button_focus: FocusHandle,
    row_focus: FocusHandle,
    disabled_focus: FocusHandle,
    button_clicks: Rc<Cell<usize>>,
}

impl ControlLookHarness {
    fn new(cx: &mut Context<Self>, button_clicks: Rc<Cell<usize>>) -> Self {
        install_focus_origin(cx);
        Self {
            root_focus: cx.focus_handle(),
            button_focus: control_focus_handle(cx),
            row_focus: control_focus_handle(cx),
            disabled_focus: control_focus_handle(cx),
            button_clicks,
        }
    }
}

impl Render for ControlLookHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if window.focused(cx).is_none() {
            window.focus(&self.root_focus, cx);
        }
        sync_focus_origin(window, cx);
        let palette = raktar_app::theme::palette_for(cx);
        let origin = window_focus_origin(window, cx);
        let clicks = self.button_clicks.clone();
        let button = apply_control_look(
            div()
                .id("test-button")
                .debug_selector(|| "test-button".to_string())
                .role(Role::Button)
                .aria_label("Action")
                .px(px(12.0))
                .py(px(6.0))
                .border_1()
                .border_color(rgb(palette.border))
                .on_click(move |_: &ClickEvent, _, _| clicks.set(clicks.get() + 1))
                .child("Action"),
            Some(&self.button_focus),
            ControlLook::button(palette, origin, true),
        );
        let row = apply_control_look(
            div()
                .id("test-row")
                .debug_selector(|| "test-row".to_string())
                .role(Role::Button)
                .aria_label("Row")
                .px(px(12.0))
                .py(px(4.0))
                .child("Row"),
            Some(&self.row_focus),
            ControlLook::row(palette, origin, true),
        );
        let baseline_row = div()
            .id("baseline-row")
            .debug_selector(|| "baseline-row".to_string())
            .px(px(12.0))
            .py(px(4.0))
            .child("Row");
        let disabled_row = apply_control_look(
            div()
                .id("disabled-row")
                .debug_selector(|| "disabled-row".to_string())
                .role(Role::Button)
                .aria_label("Row")
                .px(px(12.0))
                .py(px(4.0))
                .child("Row"),
            Some(&self.disabled_focus),
            ControlLook::row(palette, origin, false),
        );
        let disabled_reason_button = apply_control_look(
            div()
                .id("disabled-reason-button")
                .debug_selector(|| "disabled-reason-button".to_string())
                .role(Role::Button)
                .aria_label("Busy action")
                .px(px(12.0))
                .py(px(4.0))
                .child("Busy"),
            None,
            ControlLook::button(palette, origin, false)
                .with_disabled_reason(Some("Busy right now")),
        );
        let free_space = div()
            .id("free-space")
            .debug_selector(|| "free-space".to_string())
            .h(px(40.0))
            .w_full();
        let body = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .bg(rgb(palette.background))
            .on_any_mouse_down(|_event, window, _cx| {
                window.prevent_default();
            })
            .child(focus_origin_watcher())
            .child(button)
            .child(row)
            .child(baseline_row)
            .child(disabled_row)
            .child(disabled_reason_button)
            .child(free_space);
        div()
            .id("harness-root")
            .size_full()
            .track_focus(&self.root_focus)
            .on_key_down(|event, window, cx| {
                if handle_window_tab(event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(body)
    }
}

fn is_focused(cx: &mut VisualTestContext, handle: &FocusHandle) -> bool {
    cx.update(|window, _| handle.is_focused(window))
}

fn mark_visible(cx: &mut VisualTestContext, handle: &FocusHandle, kind: ControlKind) -> bool {
    cx.update(|window, cx| focus_mark_visible(handle, kind, window, cx))
}

fn has_focus_mark_quad(
    cx: &mut VisualTestContext,
    selector: &'static str,
    palette: Palette,
) -> bool {
    let bounds = cx.debug_bounds(selector).expect("element bounds");
    let mark = Hsla::from(rgb(palette.focus_mark));
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            let matches_color = (quad.border_color.h - mark.h).abs() < 0.01
                && (quad.border_color.s - mark.s).abs() < 0.01
                && (quad.border_color.l - mark.l).abs() < 0.01
                && quad.border_color.a > 0.9;
            let dx = (quad.bounds.origin.x.0 - bounds.origin.x.as_f32() * scale).abs();
            let dy = (quad.bounds.origin.y.0 - bounds.origin.y.as_f32() * scale).abs();
            matches_color && dx <= 2.0 && dy <= 2.0
        })
    })
}

fn assert_same_size(
    label: &str,
    expected: gpui::Bounds<gpui::Pixels>,
    actual: gpui::Bounds<gpui::Pixels>,
) {
    let dw = (expected.size.width.as_f32() - actual.size.width.as_f32()).abs();
    let dh = (expected.size.height.as_f32() - actual.size.height.as_f32()).abs();
    assert!(
        dw <= PLACE_TOLERANCE && dh <= PLACE_TOLERANCE,
        "{label} changed size: expected={expected:?} actual={actual:?}",
    );
}

#[gpui::test]
fn b60_b61_b63_k1_k2_focus_step_origin_and_borderless_size_match_main(cx: &mut TestAppContext) {
    cx.update(|app| app.set_global(Theme::light()));
    let clicks = Rc::new(Cell::new(0));
    let clicks_in = clicks.clone();
    let (view, visual) = cx.add_window_view(|_window, cx| ControlLookHarness::new(cx, clicks_in));
    support::activate(visual);
    support::draw(visual);

    let button_focus = view.read_with(visual, |v, _| v.button_focus.clone());
    let row_focus = view.read_with(visual, |v, _| v.row_focus.clone());
    let disabled_focus = view.read_with(visual, |v, _| v.disabled_focus.clone());

    // K2: borderless control has the exact same size as main's plain borderless div
    // without focus, with focus, and when disabled.
    let baseline = visual.debug_bounds("baseline-row").expect("baseline row");
    let row_unfocused = visual.debug_bounds("test-row").expect("row unfocused");
    let row_disabled = visual.debug_bounds("disabled-row").expect("row disabled");
    assert_same_size("borderless unfocused", baseline, row_unfocused);
    assert_same_size("borderless disabled", baseline, row_disabled);

    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(has_focus_mark_quad(visual, "test-button", LIGHT_PALETTE));

    // K1 example 2: press a free place that takes no focus -> button keeps focus and mark.
    let free = visual.debug_bounds("free-space").expect("free space");
    visual.simulate_click(free.center(), Modifiers::none());
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(has_focus_mark_quad(visual, "test-button", LIGHT_PALETTE));

    support::press(visual, "enter");
    support::draw(visual);
    assert_eq!(clicks.get(), 1);
    support::press(visual, "space");
    support::draw(visual);
    assert_eq!(clicks.get(), 2);

    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));
    assert!(mark_visible(visual, &row_focus, ControlKind::Row));
    // R11d: borderless control paints a real visible mark quad in light palette with no size change.
    assert!(has_focus_mark_quad(visual, "test-row", LIGHT_PALETTE));
    let row_focused = visual.debug_bounds("test-row").expect("row focused");
    assert_same_size("borderless focused", baseline, row_focused);

    // R1: pointer press ON the focused control hides its mark even when focus handle does not change.
    let row_bounds = visual.debug_bounds("test-row").expect("row bounds");
    visual.simulate_click(row_bounds.center(), Modifiers::none());
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));
    assert!(!mark_visible(visual, &row_focus, ControlKind::Row));
    assert!(!has_focus_mark_quad(visual, "test-row", LIGHT_PALETTE));

    // Tab skips disabled control and wraps back to button.
    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(!is_focused(visual, &disabled_focus));

    // R1: pointer press ON focused button hides its mark while focus stays on it.
    let button_bounds = visual.debug_bounds("test-button").expect("button bounds");
    visual.simulate_click(button_bounds.center(), Modifiers::none());
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(!has_focus_mark_quad(visual, "test-button", LIGHT_PALETTE));

    // Shift+Tab wraps back to row and skips disabled.
    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));
    assert!(has_focus_mark_quad(visual, "test-row", LIGHT_PALETTE));

    // R1: pointer press moving focus to another control hides the mark.
    let button_bounds = visual.debug_bounds("test-button").expect("button bounds");
    visual.simulate_click(button_bounds.center(), Modifiers::none());
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(!has_focus_mark_quad(visual, "test-button", LIGHT_PALETTE));

    // K1 example 1: press a key that does not move focus -> mark stays hidden.
    support::press(visual, "a");
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(!has_focus_mark_quad(visual, "test-button", LIGHT_PALETTE));

    // Click row -> no focus mark.
    let row_bounds = visual.debug_bounds("test-row").expect("row bounds");
    visual.simulate_click(row_bounds.center(), Modifiers::none());
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));
    assert!(!mark_visible(visual, &row_focus, ControlKind::Row));

    // Click disabled row -> does not focus it.
    let disabled_bounds = visual.debug_bounds("disabled-row").expect("disabled row");
    visual.simulate_click(disabled_bounds.center(), Modifiers::none());
    support::draw(visual);
    assert!(!is_focused(visual, &disabled_focus));

    // R8: apply_control_look always sets DISABLED_DESCRIPTION and keeps any existing reason.
    let tree = support::a11y_tree(visual);
    assert!(tree.contains(DISABLED_DESCRIPTION));
    assert!(tree.contains("Disabled, Busy right now"));

    // Dark palette shows its own focus mark on bordered and borderless controls after Tab.
    visual.update(|_, app| app.set_global(Theme::dark()));
    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(visual, "test-button", DARK_PALETTE));
    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(visual, "test-row", DARK_PALETTE));
}

#[gpui::test]
fn b60_b61_r1_error_window_tab_and_pointer_press_rules(cx: &mut TestAppContext) {
    cx.update(|app| app.set_global(Theme::light()));
    let (_view, visual) = cx.add_window_view(|_window, cx| {
        ErrorDialog::new("Startup failed".to_string(), ErrorOrigin::Startup, cx)
    });
    support::activate(visual);
    support::draw(visual);

    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(
        visual,
        "error-dialog-quit",
        LIGHT_PALETTE
    ));

    // R1 rule 2: press on free space keeps focus and mark.
    let quit = visual
        .debug_bounds("error-dialog-quit")
        .expect("quit bounds");
    let free = gpui::point(px(6.0), px(6.0));
    visual.simulate_click(free, Modifiers::none());
    support::draw(visual);
    assert!(has_focus_mark_quad(
        visual,
        "error-dialog-quit",
        LIGHT_PALETTE
    ));

    // R1 rule 1: press on the focused Quit button hides its mark immediately.
    visual.simulate_mouse_down(quit.center(), MouseButton::Left, Modifiers::none());
    support::draw(visual);
    assert!(!has_focus_mark_quad(
        visual,
        "error-dialog-quit",
        LIGHT_PALETTE
    ));
    visual.simulate_mouse_up(free, MouseButton::Left, Modifiers::none());
    support::draw(visual);

    // Shift+Tab brings the keyboard mark back.
    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(
        visual,
        "error-dialog-quit",
        LIGHT_PALETTE
    ));
}

struct DialogHarness {
    dialog: Entity<DialogView>,
}

impl Render for DialogHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_focus_origin(window, cx);
        div()
            .id("dialog-harness-root")
            .relative()
            .size_full()
            .child(focus_origin_watcher())
            .child(self.dialog.clone())
    }
}

#[gpui::test]
fn b61_r1_dialog_pointer_press_rules(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (_view, visual) = cx.add_window_view(|window, cx| {
        let parts = cx.new(|_| OpenPartsState::new());
        let dialog = cx.new(|cx| DialogView::new(cx, parts));
        dialog.update(cx, |view, cx| {
            view.open(
                Dialog::new("Confirm action", "Check this choice.", "Confirm"),
                window,
                cx,
            );
        });
        DialogHarness { dialog }
    });
    support::activate(visual);
    support::draw(visual);

    // Tab focuses Cancel with a visible painted borderless focus mark.
    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(visual, "dialog-cancel", LIGHT_PALETTE));

    // Rule 2: press on free space leaves the focus mark on Cancel.
    let free = gpui::point(px(6.0), px(6.0));
    visual.simulate_click(free, Modifiers::none());
    support::draw(visual);
    assert!(has_focus_mark_quad(visual, "dialog-cancel", LIGHT_PALETTE));

    // Rule 1: pointer press on the same focused Cancel button hides its mark.
    let cancel = visual.debug_bounds("dialog-cancel").expect("cancel bounds");
    visual.simulate_mouse_down(cancel.center(), MouseButton::Left, Modifiers::none());
    support::draw(visual);
    assert!(!has_focus_mark_quad(visual, "dialog-cancel", LIGHT_PALETTE));
    visual.simulate_mouse_up(free, MouseButton::Left, Modifiers::none());
    support::draw(visual);

    // Tab moves to Confirm with mark, then Rule 3: pointer press moves focus to Cancel with no mark.
    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(visual, "dialog-confirm", LIGHT_PALETTE));
    visual.simulate_mouse_down(cancel.center(), MouseButton::Left, Modifiers::none());
    support::draw(visual);
    assert!(!has_focus_mark_quad(
        visual,
        "dialog-confirm",
        LIGHT_PALETTE
    ));
    assert!(!has_focus_mark_quad(visual, "dialog-cancel", LIGHT_PALETTE));
    visual.simulate_mouse_up(free, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn r6_focus_origin_is_tracked_per_window(cx: &mut TestAppContext) {
    cx.update(|app| app.set_global(Theme::light()));
    let clicks_a = Rc::new(Cell::new(0));
    let clicks_b = Rc::new(Cell::new(0));
    let handle_a = cx
        .add_window(|_window, cx| ControlLookHarness::new(cx, clicks_a.clone()))
        .into();
    let handle_b = cx
        .add_window(|_window, cx| ControlLookHarness::new(cx, clicks_b.clone()))
        .into();
    let mut visual_a = VisualTestContext::from_window(handle_a, cx);
    support::activate(&mut visual_a);
    support::draw(&mut visual_a);
    support::press(&mut visual_a, "tab");
    support::draw(&mut visual_a);
    assert_eq!(
        visual_a.update(|window, cx| window_focus_origin(window, cx)),
        FocusOrigin::Keyboard
    );

    let mut visual_b = VisualTestContext::from_window(handle_b, cx);
    support::draw(&mut visual_b);
    assert_eq!(
        visual_b.update(|window, cx| window_focus_origin(window, cx)),
        FocusOrigin::Pointer
    );
    assert_eq!(visual_b.update(|_, cx| tracked_window_focus_count(cx)), 2);

    // U5: closing window A removes its tracked focus state.
    visual_a.update(|window, _| window.remove_window());
    support::draw(&mut visual_b);
    assert_eq!(visual_b.update(|_, cx| tracked_window_focus_count(cx)), 1);
}

struct TextFieldTabHarness {
    field: Entity<TextFieldView>,
    other_focus: FocusHandle,
}

impl Render for TextFieldTabHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = raktar_app::theme::palette_for(cx);
        div()
            .id("tf-tab-root")
            .size_full()
            .flex()
            .flex_col()
            .child(self.field.clone())
            .child(apply_control_look(
                div()
                    .id("tf-tab-other")
                    .role(Role::Button)
                    .aria_label("Other")
                    .child("Other"),
                Some(&self.other_focus),
                ControlLook::button(palette, FocusOrigin::Keyboard, true),
            ))
    }
}

#[gpui::test]
fn r12_text_field_ignores_ctrl_tab_and_alt_tab_but_moves_on_plain_tab(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (view, visual) = cx.add_window_view(|window, cx| {
        let parts = cx.new(|_| OpenPartsState::new());
        let model = TextModel::new(TextConfig::single_line());
        let field = cx.new(|cx| {
            TextFieldView::new(
                window,
                cx,
                parts,
                model,
                TextFieldProps::new("Name").width(200.0),
            )
        });
        field.update(cx, |field, cx| field.focus(window, cx));
        TextFieldTabHarness {
            field,
            other_focus: control_focus_handle(cx),
        }
    });
    support::activate(visual);
    support::draw(visual);

    let field_focus = view.read_with(visual, |v, cx| v.field.read(cx).focus_handle().clone());
    let other_focus = view.read_with(visual, |v, _| v.other_focus.clone());
    assert!(is_focused(visual, &field_focus));

    support::press(visual, "ctrl-tab");
    support::draw(visual);
    assert!(
        is_focused(visual, &field_focus),
        "Ctrl+Tab must not move focus out of TextField"
    );

    support::press(visual, "alt-tab");
    support::draw(visual);
    assert!(
        is_focused(visual, &field_focus),
        "Alt+Tab must not move focus out of TextField"
    );

    support::press(visual, "tab");
    support::draw(visual);
    assert!(
        is_focused(visual, &other_focus),
        "Plain Tab must move focus out of TextField"
    );
}

#[gpui::test]
fn u2_open_composition_blocks_tab_without_ending_composition(cx: &mut TestAppContext) {
    cx.update(|app| {
        app.set_global(Theme::light());
        install_focus_origin(app);
    });
    let (view, visual) = cx.add_window_view(|window, cx| {
        let parts = cx.new(|_| OpenPartsState::new());
        let model = TextModel::new(TextConfig::single_line());
        let field = cx.new(|cx| {
            TextFieldView::new(
                window,
                cx,
                parts,
                model,
                TextFieldProps::new("Name").width(200.0),
            )
        });
        field.update(cx, |field, cx| {
            field.focus(window, cx);
            field.replace_and_mark_text_in_range(None, "ni", None, window, cx);
        });
        TextFieldTabHarness {
            field,
            other_focus: control_focus_handle(cx),
        }
    });
    support::activate(visual);
    support::draw(visual);

    let field = view.read_with(visual, |v, _| v.field.clone());
    let field_focus = field.read_with(visual, |f, _| f.focus_handle().clone());
    let other_focus = view.read_with(visual, |v, _| v.other_focus.clone());
    assert!(is_focused(visual, &field_focus));
    assert!(field.read_with(visual, |f, _| f.composition_range().is_some()));

    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &field_focus));
    assert!(!is_focused(visual, &other_focus));
    assert!(
        field.read_with(visual, |f, _| f.composition_range().is_some()),
        "Tab must not end an open IME composition"
    );

    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(is_focused(visual, &field_focus));
    assert!(field.read_with(visual, |f, _| f.composition_range().is_some()));
}
