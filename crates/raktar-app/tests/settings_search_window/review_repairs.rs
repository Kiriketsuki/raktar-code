//! GPUI window tests for review repairs M2 to M6, L2 and L3.

use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use raktar_app::settings_search_texts as search_texts;

use super::{
    FRAME_DRAW_LIMIT, QUERY_CLOCK, ROW_CLOCK_ID, SHORT_WIDTH, THRESHOLD_HEIGHT, THRESHOLD_NARROW,
    click_selector, focused_handle, open_app, open_settings, resize_and_draw, search_field_focused,
    support, type_in_search_box,
};

const PLACE_TOLERANCE: f32 = 1.0;
const NAV_SCROLL_BAR_ID: &str = "scroll-bar-settings-nav";
const SHORT_NAV_HEIGHT: i32 = 360;
const SHORT_NARROW_HEIGHT: i32 = 260;
const RIGHT_EDGE_INSET: f32 = 6.0;
const QUERY_THE: &str = "the";
const LANGUAGE_SYSTEM_ID: &str = "settings-language-system";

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

#[gpui::test]
fn m3_nav_scrollbar_stays_below_search_box_and_narrow_trigger(cx: &mut TestAppContext) {
    let (_dir, window, mut visual) = open_app(cx, "m3-nav-bar", SHORT_WIDTH, SHORT_NAV_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_THE);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    let search_box =
        support::bounds_of(&mut visual, search_texts::SEARCH_BOX_ID).expect("search box bounds");
    let nav_bar = support::bounds_of(&mut visual, NAV_SCROLL_BAR_ID).expect("nav scroll bar");
    assert!(
        nav_bar.origin.y.as_f32() >= search_box.bottom().as_f32() - PLACE_TOLERANCE,
        "nav scroll bar overlaps search box: bar={nav_bar:?} search_box={search_box:?}",
    );

    // Clicking the right 6 px of the search box focuses the field instead of the scroll bar.
    click_selector(&mut visual, LANGUAGE_SYSTEM_ID);
    assert!(!search_field_focused(&mut visual, window));
    let right_click = point(
        search_box.right() - px(RIGHT_EDGE_INSET),
        search_box.center().y,
    );
    visual.simulate_click(right_click, Modifiers::none());
    support::draw(&mut visual);
    assert!(search_field_focused(&mut visual, window));

    // In a short narrow window, the scroll bar stays below the search icon trigger.
    support::press(&mut visual, "escape");
    support::draw(&mut visual);
    resize_and_draw(&mut visual, THRESHOLD_NARROW, SHORT_NARROW_HEIGHT);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    let trigger = support::bounds_of(&mut visual, search_texts::SEARCH_TRIGGER_ID)
        .expect("narrow trigger bounds");
    let narrow_bar = support::bounds_of(&mut visual, NAV_SCROLL_BAR_ID).expect("narrow nav bar");
    assert!(
        narrow_bar.origin.y.as_f32() >= trigger.bottom().as_f32() - PLACE_TOLERANCE,
        "narrow nav bar overlaps trigger: bar={narrow_bar:?} trigger={trigger:?}",
    );
    let trigger_right = point(trigger.right() - px(RIGHT_EDGE_INSET), trigger.center().y);
    visual.simulate_click(trigger_right, Modifiers::none());
    support::draw(&mut visual);
    assert!(support::bounds_of(&mut visual, search_texts::SEARCH_OVERLAY_ID).is_some());
}

const NAV_SCROLL_ID: &str = "settings-nav-scroll";
const NAV_PROVIDERS_ID: &str = "settings-nav-providers";
const RESULT_COUNT_THE: usize = 10;
const PAGE_COUNT_ALL: usize = 5;

fn assert_row_inside_nav_scroll(visual: &mut VisualTestContext, selector: &str) {
    let nav = support::bounds_of(visual, NAV_SCROLL_ID).expect("nav scroll bounds");
    let row = support::bounds_of(visual, selector)
        .unwrap_or_else(|| panic!("expected bounds for {selector}"));
    assert!(
        row.origin.y.as_f32() >= nav.origin.y.as_f32() - PLACE_TOLERANCE
            && row.bottom().as_f32() <= nav.bottom().as_f32() + PLACE_TOLERANCE,
        "{selector} outside nav scroll viewport: row={row:?} nav={nav:?}",
    );
}

#[gpui::test]
fn m4_tab_through_wide_results_and_pages_scrolls_focused_row_into_view(cx: &mut TestAppContext) {
    let (_dir, _window, mut visual) = open_app(cx, "m4-tab-scroll", SHORT_WIDTH, SHORT_NAV_HEIGHT);
    open_settings(&mut visual);
    type_in_search_box(&mut visual, QUERY_THE);
    support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);

    // Tab through all 10 results so the lowest result (Environment variables) takes focus.
    for _ in 0..RESULT_COUNT_THE {
        support::press(&mut visual, "tab");
        support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    }
    let last_result = search_texts::result_element_id(raktar_app::providers_page::ROW_VARIABLES_ID);
    assert_row_inside_nav_scroll(&mut visual, &last_result);

    // Continue tabbing into the 5 page entries below the results so Providers enters view.
    for _ in 0..PAGE_COUNT_ALL {
        support::press(&mut visual, "tab");
        support::draw_requested_frames(&mut visual, FRAME_DRAW_LIMIT);
    }
    assert_row_inside_nav_scroll(&mut visual, NAV_PROVIDERS_ID);
}
