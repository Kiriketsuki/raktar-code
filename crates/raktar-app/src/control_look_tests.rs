use gpui::{Context, Keystroke, Render, VisualTestContext, div};

use super::*;
use crate::theme::LIGHT_PALETTE;

#[test]
fn k2_borderless_focus_mark_uses_two_pixel_inset_shadow_with_no_border() {
    let style = focus_mark_style(StyleRefinement::default(), LIGHT_PALETTE.focus_mark, false);
    assert!(style.border_color.is_none());
    let shadows = style.box_shadow.expect("inset shadow");
    assert_eq!(shadows.len(), 1);
    assert!(shadows[0].inset);
    assert_eq!(shadows[0].spread_radius, px(FOCUS_MARK_BORDERLESS_SPREAD));
    assert_eq!(shadows[0].blur_radius, px(0.0));
    assert_eq!(shadows[0].color, Hsla::from(rgb(LIGHT_PALETTE.focus_mark)));
}

#[test]
fn k2_bordered_focus_mark_sets_border_color_and_one_pixel_inset_shadow() {
    let style = focus_mark_style(StyleRefinement::default(), LIGHT_PALETTE.focus_mark, true);
    assert_eq!(
        style.border_color,
        Some(Hsla::from(rgb(LIGHT_PALETTE.focus_mark)))
    );
    let shadows = style.box_shadow.expect("inset shadow");
    assert_eq!(shadows.len(), 1);
    assert!(shadows[0].inset);
    assert_eq!(shadows[0].spread_radius, px(FOCUS_MARK_RING_SPREAD));
}

struct RowTabView {
    field: FocusHandle,
    row_btn: FocusHandle,
}

impl Render for RowTabView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin = window_focus_origin(window, cx);
        with_window_focus_watcher(
            div()
                .id("k6-root")
                .on_key_down(|event, window, cx| {
                    let _ = handle_window_tab(event, window, cx);
                })
                .child(apply_control_look(
                    div().id("k6-field"),
                    Some(&self.field),
                    ControlLook::text_field(LIGHT_PALETTE, origin, true, false),
                ))
                .child(apply_control_look(
                    div().id("k6-row-btn"),
                    Some(&self.row_btn),
                    ControlLook::row(LIGHT_PALETTE, origin, true).as_button(),
                )),
        )
    }
}

#[gpui::test]
fn k6_tab_reaches_row_styled_button_and_registers_as_button(cx: &mut gpui::TestAppContext) {
    cx.update(install_focus_origin);
    let (view, vis): (_, &mut VisualTestContext) = cx.add_window_view(|_w, cx| RowTabView {
        field: control_focus_handle(cx),
        row_btn: control_focus_handle(cx),
    });
    vis.update(|w, cx| {
        w.activate_window();
        let f = view.read(cx).field.clone();
        w.focus(&f, cx);
        w.draw(cx).clear(cx);
    });
    vis.run_until_parked();
    vis.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse("tab").expect("tab"),
        is_held: false,
        prefer_character_input: false,
    });
    vis.run_until_parked();
    vis.update(|w, cx| {
        let btn = view.read(cx).row_btn.clone();
        assert!(btn.is_focused(w));
        assert!(is_registered_button_focus(&btn, w, cx));
        assert!(!last_pointer_press_was_button(w, cx));
    });
}
