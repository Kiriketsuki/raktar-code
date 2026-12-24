mod support;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    ClickEvent, Context, FocusHandle, Hsla, Modifiers, Role, TestAppContext, VisualTestContext,
    Window, div, px, rgb,
};
use raktar_app::control_look::{
    ControlLook, apply_control_look, control_focus_handle, current_focus_origin,
    focus_mark_visible, focus_origin_watcher, handle_window_tab, install_focus_origin,
    sync_focus_origin,
};
use raktar_app::control_look_rule::ControlKind;
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::error_window::ErrorDialog;
use raktar_app::theme::{DARK_PALETTE, LIGHT_PALETTE, Palette, Theme};

const PLACE_TOLERANCE: f32 = 1.0;

struct ControlLookHarness {
    button_focus: FocusHandle,
    row_focus: FocusHandle,
    disabled_focus: FocusHandle,
    button_clicks: Rc<Cell<usize>>,
}

impl ControlLookHarness {
    fn new(cx: &mut Context<Self>, button_clicks: Rc<Cell<usize>>) -> Self {
        install_focus_origin(cx);
        Self {
            button_focus: control_focus_handle(cx),
            row_focus: control_focus_handle(cx),
            disabled_focus: control_focus_handle(cx),
            button_clicks,
        }
    }
}

impl Render for ControlLookHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        sync_focus_origin(window, cx);
        let palette = raktar_app::theme::palette_for(cx);
        let origin = current_focus_origin(cx);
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
        let free_space = div()
            .id("free-space")
            .debug_selector(|| "free-space".to_string())
            .h(px(40.0))
            .w_full();
        div()
            .id("harness-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .bg(rgb(palette.background))
            .on_key_down(|event, window, cx| {
                if handle_window_tab(event, window, cx) {
                    cx.stop_propagation();
                }
            })
            .child(focus_origin_watcher())
            .child(button)
            .child(row)
            .child(baseline_row)
            .child(disabled_row)
            .child(free_space)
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
    let row_focused = visual.debug_bounds("test-row").expect("row focused");
    assert_same_size("borderless focused", baseline, row_focused);

    // Tab skips disabled control and wraps back to button.
    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(!is_focused(visual, &disabled_focus));

    // Shift+Tab wraps back to row and skips disabled.
    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));

    // Click button -> no focus mark.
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

    // Dark palette shows its own focus mark after Tab.
    visual.update(|_, app| app.set_global(Theme::dark()));
    support::press(visual, "tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(visual, "test-button", DARK_PALETTE));
}

#[gpui::test]
fn b60_b61_error_window_tab_and_shift_tab_stay_on_quit_and_show_mark(cx: &mut TestAppContext) {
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

    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(has_focus_mark_quad(
        visual,
        "error-dialog-quit",
        LIGHT_PALETTE
    ));
}
