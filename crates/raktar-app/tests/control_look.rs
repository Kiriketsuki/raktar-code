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
    focus_origin_watcher, handle_window_tab, install_focus_origin,
};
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                .h(px(32.0))
                .px(px(12.0))
                .child("Row"),
            Some(&self.row_focus),
            ControlLook::row(palette, origin, true),
        );
        let disabled = apply_control_look(
            div()
                .id("test-disabled")
                .debug_selector(|| "test-disabled".to_string())
                .role(Role::Button)
                .aria_label("Disabled")
                .px(px(12.0))
                .py(px(6.0))
                .border_1()
                .border_color(rgb(palette.border))
                .child("Disabled"),
            Some(&self.disabled_focus),
            ControlLook::button(palette, origin, false),
        );
        div()
            .id("harness-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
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
            .child(disabled)
    }
}

fn is_focused(cx: &mut VisualTestContext, handle: &FocusHandle) -> bool {
    cx.update(|window, _| handle.is_focused(window))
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

fn assert_same_bounds(
    label: &str,
    before: gpui::Bounds<gpui::Pixels>,
    after: gpui::Bounds<gpui::Pixels>,
) {
    let dx = (before.origin.x.as_f32() - after.origin.x.as_f32()).abs();
    let dy = (before.origin.y.as_f32() - after.origin.y.as_f32()).abs();
    let dw = (before.size.width.as_f32() - after.size.width.as_f32()).abs();
    let dh = (before.size.height.as_f32() - after.size.height.as_f32()).abs();
    assert!(
        dx <= PLACE_TOLERANCE
            && dy <= PLACE_TOLERANCE
            && dw <= PLACE_TOLERANCE
            && dh <= PLACE_TOLERANCE,
        "{label} moved or resized: before={before:?} after={after:?}",
    );
}

#[gpui::test]
fn b60_b61_b63_tab_round_focus_mark_pointer_suppression_and_disabled_skip(cx: &mut TestAppContext) {
    cx.update(|app| app.set_global(Theme::light()));
    let clicks = Rc::new(Cell::new(0));
    let clicks_in = clicks.clone();
    let (view, visual) = cx.add_window_view(|_window, cx| ControlLookHarness::new(cx, clicks_in));
    support::activate(visual);
    support::draw(visual);

    let button_focus = view.read_with(visual, |v, _| v.button_focus.clone());
    let row_focus = view.read_with(visual, |v, _| v.row_focus.clone());
    let disabled_focus = view.read_with(visual, |v, _| v.disabled_focus.clone());

    let button_before = visual.debug_bounds("test-button").expect("button before");
    let row_before = visual.debug_bounds("test-row").expect("row before");

    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(has_focus_mark_quad(visual, "test-button", LIGHT_PALETTE));
    assert_same_bounds(
        "test-button",
        button_before,
        visual.debug_bounds("test-button").expect("button focused"),
    );

    support::press(visual, "enter");
    support::draw(visual);
    assert_eq!(clicks.get(), 1);
    support::press(visual, "space");
    support::draw(visual);
    assert_eq!(clicks.get(), 2);

    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));
    assert!(has_focus_mark_quad(visual, "test-row", LIGHT_PALETTE));
    assert_same_bounds(
        "test-row",
        row_before,
        visual.debug_bounds("test-row").expect("row focused"),
    );

    // Next Tab skips the disabled control and wraps back to button.
    support::press(visual, "tab");
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(!is_focused(visual, &disabled_focus));

    // Shift+Tab wraps back to row and skips disabled.
    support::press(visual, "shift-tab");
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));

    // Clicking button suppresses focus mark; clicking disabled does not focus it.
    let button_bounds = visual.debug_bounds("test-button").expect("button bounds");
    visual.simulate_click(button_bounds.center(), Modifiers::none());
    support::draw(visual);
    assert!(is_focused(visual, &button_focus));
    assert!(!has_focus_mark_quad(visual, "test-button", LIGHT_PALETTE));

    let row_bounds = visual.debug_bounds("test-row").expect("row bounds");
    visual.simulate_click(row_bounds.center(), Modifiers::none());
    support::draw(visual);
    assert!(is_focused(visual, &row_focus));
    assert!(!has_focus_mark_quad(visual, "test-row", LIGHT_PALETTE));

    let disabled_bounds = visual
        .debug_bounds("test-disabled")
        .expect("disabled bounds");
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
