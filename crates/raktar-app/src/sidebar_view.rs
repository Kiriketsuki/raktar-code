//! GPUI views for the sidebar frame, overlay and control of spec 08 B21 to B25, B51 to B53.

use gpui::{
    App, AppContext, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, actions, div, px, rgb, rgba,
};

use crate::shortcuts::{Platform, effective_sidebar_toggle_chord, shortcut_label};
use crate::sidebar_frame::{SidebarFrameView, SidebarMode};
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, MACOS_TRAFFIC_LIGHTS_WIDTH,
    OVERLAY_DIM_RGBA, SIDEBAR_OVERLAY_RIGHT_GAP, SIDEBAR_PART_HEIGHT, SIDEBAR_PART_PADDING_X,
    SIDEBAR_PART_PADDING_Y, SIDEBAR_WIDTH, TEXT_SIZE_BODY, Theme, WINDOW_CONTROL_WIDTH,
    palette_for,
};

actions!(sidebar, [ToggleSidebar]);

pub const SIDEBAR_TOGGLE_ID: &str = "sidebar-toggle";
pub const SIDEBAR_PANEL_ID: &str = "sidebar-panel";
pub const SIDEBAR_HEADER_ID: &str = "sidebar-header";
pub const SIDEBAR_LIST_ID: &str = "sidebar-list";
pub const SIDEBAR_FOOTER_ID: &str = "sidebar-footer";
pub const SIDEBAR_OVERLAY_DIM_ID: &str = "sidebar-overlay-dim";
pub const SIDEBAR_SETTINGS_ID: &str = "sidebar-settings";
const SIDEBAR_TOOLTIP_ID: &str = "sidebar-tooltip";

struct SidebarTooltip {
    text: SharedString,
}

impl Render for SidebarTooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        div()
            .id(SIDEBAR_TOOLTIP_ID)
            .debug_selector(|| SIDEBAR_TOOLTIP_ID.to_string())
            .px(px(CONTROL_PADDING_X))
            .py(px(CONTROL_PADDING_Y))
            .bg(rgb(palette.panel))
            .border_1()
            .border_color(rgb(palette.border))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(palette.foreground))
            .child(self.text.clone())
    }
}

pub fn sidebar_control_label(view: &SidebarFrameView) -> &'static str {
    if view.sidebar == SidebarMode::Docked {
        texts::SIDEBAR_HIDE_LABEL
    } else {
        texts::SIDEBAR_SHOW_LABEL
    }
}

pub fn sidebar_control_tooltip(view: &SidebarFrameView, platform: Platform) -> String {
    let label = sidebar_control_label(view);
    let chord = effective_sidebar_toggle_chord();
    texts::sidebar_tooltip_text(label, &shortcut_label(&chord, platform))
}

pub fn render_sidebar_control(
    theme: &Theme,
    view: &SidebarFrameView,
    platform: Platform,
    focus: &FocusHandle,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = sidebar_control_label(view);
    let tooltip = sidebar_control_tooltip(view, platform);
    let tooltip_for_view = tooltip.clone();
    let mut control = div()
        .id(SIDEBAR_TOGGLE_ID)
        .debug_selector(|| SIDEBAR_TOGGLE_ID.to_string())
        .flex()
        .items_center()
        .justify_center()
        .h_full()
        .w(px(WINDOW_CONTROL_WIDTH))
        .track_focus(focus)
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(label)
        .aria_description(tooltip)
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(click)
        .tooltip(move |_window, cx| {
            let text: SharedString = tooltip_for_view.clone().into();
            cx.new(|_| SidebarTooltip { text }).into()
        })
        .child(texts::SIDEBAR_TOGGLE_SYMBOL);
    if cfg!(target_os = "macos") {
        control = control.ml(px(MACOS_TRAFFIC_LIGHTS_WIDTH));
    }
    control
}

pub fn render_sidebar_settings_control(
    theme: &Theme,
    focus: &FocusHandle,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SIDEBAR_SETTINGS_ID)
        .debug_selector(|| SIDEBAR_SETTINGS_ID.to_string())
        .track_focus(focus)
        .tab_stop(true)
        .role(Role::Button)
        .aria_label(texts::SIDEBAR_SETTINGS_LABEL)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(click)
        .child(texts::SIDEBAR_SETTINGS_LABEL)
}

pub fn render_sidebar_panel(theme: &Theme, settings_control: impl IntoElement) -> impl IntoElement {
    div()
        .id(SIDEBAR_PANEL_ID)
        .debug_selector(|| SIDEBAR_PANEL_ID.to_string())
        .flex_none()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .child(sidebar_body(theme, settings_control))
}

pub fn render_sidebar_overlay(
    theme: &Theme,
    focus: &FocusHandle,
    close_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    settings_control: impl IntoElement,
) -> impl IntoElement {
    div()
        .id("sidebar-overlay")
        .occlude()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .size_full()
        .on_mouse_down(MouseButton::Left, close_press)
        .child(
            div()
                .id(SIDEBAR_OVERLAY_DIM_ID)
                .debug_selector(|| SIDEBAR_OVERLAY_DIM_ID.to_string())
                .absolute()
                .top(px(0.0))
                .bottom(px(0.0))
                .right(px(0.0))
                .w(px(SIDEBAR_OVERLAY_RIGHT_GAP))
                .bg(rgba(OVERLAY_DIM_RGBA)),
        )
        .child(
            div()
                .id(SIDEBAR_PANEL_ID)
                .debug_selector(|| SIDEBAR_PANEL_ID.to_string())
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .bottom(px(0.0))
                .right(px(SIDEBAR_OVERLAY_RIGHT_GAP))
                .track_focus(focus)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(sidebar_body(theme, settings_control)),
        )
}

fn sidebar_body(theme: &Theme, settings_control: impl IntoElement) -> impl IntoElement {
    div()
        .id("sidebar-body")
        .role(Role::Complementary)
        .aria_label(texts::SIDEBAR_ARIA_LABEL)
        .flex()
        .flex_col()
        .size_full()
        .bg(rgb(theme.palette.sidebar))
        .border_r_1()
        .border_color(rgb(theme.palette.border))
        .child(header_part())
        .child(list_placeholder(theme))
        .child(footer_part(settings_control))
}

fn header_part() -> impl IntoElement {
    div()
        .id("sidebar-header-part")
        .debug_selector(|| SIDEBAR_HEADER_ID.to_string())
        .flex_none()
        .px(px(SIDEBAR_PART_PADDING_X))
        .h(px(SIDEBAR_PART_HEIGHT))
}

fn list_placeholder(theme: &Theme) -> impl IntoElement {
    div()
        .id(SIDEBAR_LIST_ID)
        .debug_selector(|| SIDEBAR_LIST_ID.to_string())
        .role(Role::List)
        .aria_label(texts::SIDEBAR_LIST_ARIA_LABEL)
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .px(px(SIDEBAR_PART_PADDING_X))
        .py(px(SIDEBAR_PART_PADDING_Y))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(texts::SIDEBAR_LIST_PLACEHOLDER)
}

fn footer_part(settings_control: impl IntoElement) -> impl IntoElement {
    div()
        .id("sidebar-footer-part")
        .debug_selector(|| SIDEBAR_FOOTER_ID.to_string())
        .flex_none()
        .flex()
        .items_center()
        .px(px(SIDEBAR_PART_PADDING_X))
        .h(px(SIDEBAR_PART_HEIGHT))
        .child(settings_control)
}
