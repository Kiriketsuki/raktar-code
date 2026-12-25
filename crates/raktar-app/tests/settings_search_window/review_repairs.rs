//! GPUI window tests for review repairs M2 to M6, L2 and L3.

use gpui::{TestAppContext, VisualTestContext};
use raktar_app::settings_search_texts as search_texts;

use super::{
    FRAME_DRAW_LIMIT, QUERY_CLOCK, ROW_CLOCK_ID, THRESHOLD_HEIGHT, THRESHOLD_NARROW,
    click_selector, focused_handle, open_app, open_settings, search_field_focused, support,
};

fn assert_focus_is_rendered(visual: &mut VisualTestContext) {
    let handle = focused_handle(visual).expect("focused handle");
    assert!(
        visual.update(|window, _| handle.is_rendered(window)),
        "focus landed on an unrendered handle",
    );
}

#[gpui::test]
fn m2_tab_in_cleared_narrow_overlay_stays_on_search_field_never_stale_result(
    cx: &mut TestAppContext,
) {
    let (_dir, window, mut visual) =
        open_app(cx, "m2-stale-tab", THRESHOLD_NARROW, THRESHOLD_HEIGHT);
    open_settings(&mut visual);
    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    visual.simulate_input(QUERY_CLOCK);
    support::draw(&mut visual);

    // Clear via Escape (overlay stays open) and press Tab: focus must stay on search field.
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
    assert!(search_field_focused(&mut visual, window));
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(search_field_focused(&mut visual, window));
    assert_focus_is_rendered(&mut visual);

    // Select a result in narrow overlay, reopen empty overlay, and press Tab.
    visual.simulate_input(QUERY_CLOCK);
    support::draw(&mut visual);
    let result_id = search_texts::result_element_id(ROW_CLOCK_ID);
    click_selector(&mut visual, &result_id);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_none());

    click_selector(&mut visual, search_texts::SEARCH_TRIGGER_ID);
    assert!(search_field_focused(&mut visual, window));
    support::press(&mut visual, "tab");
    support::draw(&mut visual);
    assert!(search_field_focused(&mut visual, window));
    assert_focus_is_rendered(&mut visual);
}
