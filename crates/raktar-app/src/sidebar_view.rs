//! GPUI views for the sidebar frame, overlay and control of spec 08 B21 to B25, B51 to B53.

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Div, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Render, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, actions, div, px, rgb, rgba,
};

use crate::control_look::{ControlLook, apply_control_look, with_sign_control_hint};
use crate::control_look_rule::FocusOrigin;
use crate::shortcuts::{Chord, Platform, shortcut_label};
use crate::sidebar_frame::{SidebarFrameView, SidebarMode};
use crate::texts;
use crate::theme::{
    CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, MACOS_TRAFFIC_LIGHTS_WIDTH,
    OVERLAY_DIM_RGBA, SIDEBAR_OVERLAY_RIGHT_GAP, SIDEBAR_PART_HEIGHT, SIDEBAR_PART_PADDING_X,
    SIDEBAR_WIDTH, TEXT_SIZE_BODY, Theme, WINDOW_CONTROL_WIDTH, palette_for,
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

pub(crate) struct SidebarTooltip {
    text: SharedString,
}

pub(crate) fn sidebar_tooltip_entity(text: String, cx: &mut App) -> gpui::Entity<SidebarTooltip> {
    let text: SharedString = text.into();
    cx.new(|_| SidebarTooltip { text })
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

pub fn sidebar_control_tooltip(
    view: &SidebarFrameView,
    platform: Platform,
    chord: &Chord,
) -> String {
    let label = sidebar_control_label(view);
    texts::sidebar_tooltip_text(label, &shortcut_label(chord, platform))
}

pub struct SidebarControlProps<'a> {
    pub theme: &'a Theme,
    pub view: &'a SidebarFrameView,
    pub platform: Platform,
    pub chord: Option<&'a Chord>,
    pub focus: &'a FocusHandle,
    pub origin: FocusOrigin,
    pub reserve_macos_traffic_lights: bool,
}

pub fn render_sidebar_control(
    props: SidebarControlProps<'_>,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = sidebar_control_label(props.view);
    let shortcut = props
        .chord
        .map(|chord| shortcut_label(chord, props.platform));
    let button = with_sign_control_hint(
        div()
            .id(SIDEBAR_TOGGLE_ID)
            .debug_selector(|| SIDEBAR_TOGGLE_ID.to_string())
            .flex()
            .items_center()
            .justify_center()
            .h_full()
            .w(px(WINDOW_CONTROL_WIDTH))
            .role(Role::Button)
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(props.theme.palette.foreground))
            .on_click(click)
            .child(texts::SIDEBAR_TOGGLE_SYMBOL),
        SIDEBAR_TOGGLE_ID,
        label,
        shortcut,
        Some(props.focus),
        true,
    );
    let mut control = apply_control_look(
        button,
        Some(props.focus),
        ControlLook::borderless_button(props.theme.palette, props.origin, true),
    );
    if props.reserve_macos_traffic_lights {
        control = control.ml(px(MACOS_TRAFFIC_LIGHTS_WIDTH));
    }
    control
}

pub struct SidebarContent {
    pub header: AnyElement,
    pub list: AnyElement,
    pub footer_extra: Option<AnyElement>,
}

pub fn render_sidebar_settings_control(
    theme: &Theme,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    apply_control_look(
        div()
            .id(SIDEBAR_SETTINGS_ID)
            .debug_selector(|| SIDEBAR_SETTINGS_ID.to_string())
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
            .child(texts::SIDEBAR_SETTINGS_LABEL),
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}

pub fn render_sidebar_panel(
    theme: &Theme,
    content: SidebarContent,
    settings_control: impl IntoElement,
) -> Stateful<Div> {
    div()
        .id(SIDEBAR_PANEL_ID)
        .debug_selector(|| SIDEBAR_PANEL_ID.to_string())
        .flex_none()
        .w(px(SIDEBAR_WIDTH))
        .h_full()
        .child(sidebar_body(theme, content, settings_control))
}

pub fn render_sidebar_overlay(
    theme: &Theme,
    focus: &FocusHandle,
    content: SidebarContent,
    close_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    settings_control: impl IntoElement,
) -> Stateful<Div> {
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
                .child(sidebar_body(theme, content, settings_control)),
        )
}

fn sidebar_body(
    theme: &Theme,
    content: SidebarContent,
    settings_control: impl IntoElement,
) -> impl IntoElement {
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
        .child(header_part(content.header))
        .child(content.list)
        .child(footer_part(settings_control, content.footer_extra))
}

fn header_part(child: AnyElement) -> impl IntoElement {
    div()
        .id("sidebar-header-part")
        .debug_selector(|| SIDEBAR_HEADER_ID.to_string())
        .flex_none()
        .flex()
        .items_center()
        .px(px(SIDEBAR_PART_PADDING_X))
        .h(px(SIDEBAR_PART_HEIGHT))
        .child(child)
}

fn footer_part(
    settings_control: impl IntoElement,
    footer_extra: Option<AnyElement>,
) -> impl IntoElement {
    div()
        .id("sidebar-footer-part")
        .debug_selector(|| SIDEBAR_FOOTER_ID.to_string())
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(CONTENT_GAP))
        .px(px(SIDEBAR_PART_PADDING_X))
        .h(px(SIDEBAR_PART_HEIGHT))
        .child(div().flex_none().child(settings_control))
        .children(footer_extra)
}
