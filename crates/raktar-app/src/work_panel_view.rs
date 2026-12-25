//! GPUI views for the work panel frame and tabs of spec 16.

use std::rc::Rc;

use gpui::{
    App, AppContext, ClickEvent, Context, Div, FocusHandle, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Render, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Toggled, Window, actions, div, px, rgb, rgba,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::environment_bindings::KeyboardBindings;
use crate::file_diff_view::{FileDiffHandlers, render_file_diff};
use crate::file_preview_view::{FilePreviewHandlers, render_file_preview};
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::shortcuts::{Platform, effective_work_panel_toggle_chord, shortcut_label};
use crate::theme::{
    CONTROL_PADDING_X, CONTROL_PADDING_Y, OVERLAY_DIM_RGBA, TEXT_SIZE_BODY, TOP_BAR_HEIGHT, Theme,
    WORK_PANEL_BODY_PADDING, WORK_PANEL_HEADER_HEIGHT, WORK_PANEL_TAB_HEIGHT, palette_for,
};
use crate::work_panel_model::{
    WorkPanelFrameView, WorkPanelPlacement, WorkPanelTab, WorkPanelThreadState,
};
use crate::work_panel_texts;

actions!(work_panel, [ToggleWorkPanel, ClosePanelTab]);

pub const WORK_PANEL_TOGGLE_ID: &str = "work-panel-toggle";
pub const WORK_PANEL_PANEL_ID: &str = "work-panel";
pub const WORK_PANEL_OVERLAY_ID: &str = "work-panel-overlay";
pub const WORK_PANEL_OVERLAY_DIM_ID: &str = "work-panel-overlay-dim";
pub const WORK_PANEL_TABS_ID: &str = "work-panel-tabs";
pub const WORK_PANEL_EMPTY_ID: &str = "work-panel-empty";
pub const WORK_PANEL_CONTENT_ID: &str = "work-panel-content";
pub const WORK_PANEL_HEADER_ID: &str = "thread-view-header";
pub const WORK_PANEL_CONVERSATION_ID: &str = "work-panel-conversation";
const WORK_PANEL_TOOLTIP_ID: &str = "work-panel-tooltip";

pub type WorkPanelTabAction = Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct WorkPanelTabFocus {
    pub tab: FocusHandle,
    pub close: FocusHandle,
}

#[derive(Clone)]
pub struct WorkPanelTabHandlers {
    pub select: WorkPanelTabAction,
    pub close: WorkPanelTabAction,
    pub tab_scroll: ScrollHandle,
    pub preview: Option<FilePreviewHandlers>,
    pub diff: Option<FileDiffHandlers>,
}

struct WorkPanelTooltip {
    text: SharedString,
}

impl Render for WorkPanelTooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = palette_for(cx);
        div()
            .id(WORK_PANEL_TOOLTIP_ID)
            .debug_selector(|| WORK_PANEL_TOOLTIP_ID.to_string())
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

pub fn work_panel_tab_id(index: usize) -> String {
    format!("work-panel-tab-{index}")
}

pub fn work_panel_tab_close_id(index: usize) -> String {
    format!("work-panel-tab-close-{index}")
}

pub fn work_panel_toggle_label(open: bool) -> &'static str {
    work_panel_texts::toggle_label(open)
}

pub fn work_panel_toggle_tooltip(
    open: bool,
    platform: Platform,
    bindings: Option<&KeyboardBindings>,
) -> String {
    let label = work_panel_toggle_label(open);
    match effective_work_panel_toggle_chord(bindings) {
        Some(chord) => work_panel_texts::tooltip_text(label, &shortcut_label(&chord, platform)),
        None => label.to_string(),
    }
}

pub fn render_work_panel_toggle(
    theme: &Theme,
    origin: FocusOrigin,
    enabled: bool,
    open: bool,
    bindings: Option<&KeyboardBindings>,
    focus: &FocusHandle,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label = work_panel_toggle_label(open);
    let tooltip = work_panel_toggle_tooltip(open, Platform::current(), bindings);
    let tooltip_for_view = tooltip.clone();
    let (text_color, background, border) = toggle_colors(theme, enabled, open);
    let description = if enabled {
        tooltip
    } else {
        DISABLED_DESCRIPTION.to_string()
    };
    let mut control = div()
        .id(WORK_PANEL_TOGGLE_ID)
        .debug_selector(|| WORK_PANEL_TOGGLE_ID.to_string())
        .flex()
        .items_center()
        .justify_center()
        .h(px(WORK_PANEL_TAB_HEIGHT))
        .px(px(CONTROL_PADDING_X))
        .border_1()
        .border_color(rgb(border))
        .rounded_sm()
        .bg(rgb(background))
        .role(Role::Button)
        .aria_label(label)
        .aria_description(description)
        .aria_toggled(Toggled::from(open))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(text_color))
        .tooltip(move |_window, cx| {
            let text: SharedString = tooltip_for_view.clone().into();
            cx.new(|_| WorkPanelTooltip { text }).into()
        })
        .child(work_panel_texts::TOGGLE_SYMBOL);
    if enabled {
        control = control.on_click(click);
    }
    let look = ControlLook::button(theme.palette, origin, enabled);
    apply_control_look(control, Some(focus), look)
}

fn toggle_colors(theme: &Theme, enabled: bool, open: bool) -> (u32, u32, u32) {
    let text = if enabled {
        theme.palette.foreground
    } else {
        theme.palette.muted_foreground
    };
    let background = if open {
        theme.palette.selection_background
    } else {
        theme.palette.panel
    };
    let border = if open {
        theme.palette.accent
    } else {
        theme.palette.border
    };
    (text, background, border)
}

pub fn render_work_panel_panel(
    theme: &Theme,
    origin: FocusOrigin,
    state: &WorkPanelThreadState,
    view: &WorkPanelFrameView,
    focus: &FocusHandle,
    tab_focuses: &[WorkPanelTabFocus],
    handlers: WorkPanelTabHandlers,
) -> impl IntoElement {
    let panel = div()
        .id(WORK_PANEL_PANEL_ID)
        .debug_selector(|| WORK_PANEL_PANEL_ID.to_string())
        .role(Role::Complementary)
        .aria_label(work_panel_texts::PANEL_ARIA_LABEL)
        .flex()
        .flex_col()
        .w(px(view.width as f32))
        .h_full()
        .bg(rgb(theme.palette.panel))
        .border_l_1()
        .border_color(rgb(theme.palette.border))
        .track_focus(focus)
        .child(tab_strip(theme, origin, state, tab_focuses, &handlers))
        .child(panel_content(
            theme,
            origin,
            state,
            handlers.preview.as_ref(),
            handlers.diff.as_ref(),
        ));
    match view.placement {
        WorkPanelPlacement::Overlay => panel
            .absolute()
            .right(px(0.0))
            .top(px(0.0))
            .bottom(px(0.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()),
        WorkPanelPlacement::Docked => panel.flex_none(),
        WorkPanelPlacement::Hidden => panel,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_work_panel_overlay(
    theme: &Theme,
    origin: FocusOrigin,
    state: &WorkPanelThreadState,
    view: &WorkPanelFrameView,
    focus: &FocusHandle,
    tab_focuses: &[WorkPanelTabFocus],
    handlers: WorkPanelTabHandlers,
    close_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let panel_width = view.width as f32;
    let top_inset = if cfg!(target_os = "macos") {
        -TOP_BAR_HEIGHT
    } else {
        0.0
    };
    let panel = render_work_panel_panel(theme, origin, state, view, focus, tab_focuses, handlers);
    div()
        .id(WORK_PANEL_OVERLAY_ID)
        .debug_selector(|| WORK_PANEL_OVERLAY_ID.to_string())
        .occlude()
        .absolute()
        .top(px(top_inset))
        .left(px(view.overlay_left as f32))
        .right(px(0.0))
        .bottom(px(0.0))
        .on_mouse_down(MouseButton::Left, close_press)
        .child(
            div()
                .id(WORK_PANEL_OVERLAY_DIM_ID)
                .debug_selector(|| WORK_PANEL_OVERLAY_DIM_ID.to_string())
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(panel_width))
                .bottom(px(0.0))
                .bg(rgba(OVERLAY_DIM_RGBA)),
        )
        .child(panel)
}

fn tab_strip(
    theme: &Theme,
    origin: FocusOrigin,
    state: &WorkPanelThreadState,
    tab_focuses: &[WorkPanelTabFocus],
    handlers: &WorkPanelTabHandlers,
) -> impl IntoElement {
    let mut strip = div()
        .id(WORK_PANEL_TABS_ID)
        .debug_selector(|| WORK_PANEL_TABS_ID.to_string())
        .role(Role::List)
        .aria_label(work_panel_texts::TABS_LIST_ARIA_LABEL)
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .w_full()
        .min_w(px(0.0))
        .h(px(WORK_PANEL_HEADER_HEIGHT))
        .overflow_x_scroll()
        .track_scroll(&handlers.tab_scroll)
        .border_b_1()
        .border_color(rgb(theme.palette.border));
    for (index, tab) in state.tabs().iter().enumerate() {
        let Some(focus_pair) = tab_focuses.get(index) else {
            continue;
        };
        strip = strip.child(tab_view(
            theme,
            origin,
            state,
            index,
            tab.title(),
            focus_pair,
            handlers,
        ));
    }
    strip
}

fn tab_view(
    theme: &Theme,
    origin: FocusOrigin,
    state: &WorkPanelThreadState,
    index: usize,
    title: String,
    focus: &WorkPanelTabFocus,
    handlers: &WorkPanelTabHandlers,
) -> impl IntoElement {
    let active = state.active_index() == Some(index);
    let palette = theme.palette;
    let tab_id = work_panel_tab_id(index);
    let tab_selector = tab_id.clone();
    let select_tab = handlers.select.clone();
    let close = tab_close_control(
        theme,
        origin,
        title.clone(),
        index,
        focus,
        handlers.close.clone(),
    );
    let element = div()
        .id(tab_id)
        .debug_selector(move || tab_selector.clone())
        .role(Role::Button)
        .aria_label(title.clone())
        .aria_selected(active)
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .h_full()
        .px(px(CONTROL_PADDING_X))
        .bg(rgb(if active {
            palette.selection_background
        } else {
            palette.panel
        }))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(if active {
            palette.foreground
        } else {
            palette.muted_foreground
        }))
        .on_click(move |event, window, cx| select_tab(index, event, window, cx))
        .child(title)
        .child(close);
    apply_control_look(
        element,
        Some(&focus.tab),
        ControlLook::row(palette, origin, true).as_button(),
    )
}

fn tab_close_control(
    theme: &Theme,
    origin: FocusOrigin,
    title: String,
    index: usize,
    focus: &WorkPanelTabFocus,
    close_tab: WorkPanelTabAction,
) -> impl IntoElement {
    let close_id = work_panel_tab_close_id(index);
    let close_selector = close_id.clone();
    let close_label = work_panel_texts::close_tab_label(&title);
    let element = div()
        .id(close_id)
        .debug_selector(move || close_selector.clone())
        .role(Role::Button)
        .aria_label(close_label)
        .flex()
        .items_center()
        .justify_center()
        .h_full()
        .px(px(CONTROL_PADDING_X))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            close_tab(index, event, window, cx);
        })
        .child(work_panel_texts::TAB_CLOSE_SYMBOL);
    apply_control_look(
        element,
        Some(&focus.close),
        ControlLook::borderless_button(theme.palette, origin, true),
    )
}

fn empty_panel_content(theme: &Theme) -> Stateful<Div> {
    div()
        .id(WORK_PANEL_EMPTY_ID)
        .debug_selector(|| WORK_PANEL_EMPTY_ID.to_string())
        .role(Role::Label)
        .aria_label(work_panel_texts::EMPTY_STATE_TEXT)
        .flex()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .items_center()
        .justify_center()
        .p(px(WORK_PANEL_BODY_PADDING))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(work_panel_texts::EMPTY_STATE_TEXT)
}

fn active_tab_container(child: impl IntoElement) -> Stateful<Div> {
    div()
        .id(WORK_PANEL_CONTENT_ID)
        .debug_selector(|| WORK_PANEL_CONTENT_ID.to_string())
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .p(px(WORK_PANEL_BODY_PADDING))
        .child(child)
}

fn panel_content(
    theme: &Theme,
    origin: FocusOrigin,
    state: &WorkPanelThreadState,
    preview_handlers: Option<&FilePreviewHandlers>,
    diff_handlers: Option<&FileDiffHandlers>,
) -> impl IntoElement {
    if state.tabs().is_empty() {
        return empty_panel_content(theme);
    }
    if let (
        Some(WorkPanelTab::Preview {
            file_path,
            line_target,
            preview,
        }),
        Some(preview_handlers),
    ) = (state.active_tab(), preview_handlers)
    {
        return active_tab_container(render_file_preview(
            theme,
            origin,
            file_path,
            *line_target,
            preview,
            preview_handlers,
        ));
    }
    if let (Some(WorkPanelTab::Diff(diff)), Some(diff_handlers)) =
        (state.active_tab(), diff_handlers)
    {
        return active_tab_container(render_file_diff(theme, diff, diff_handlers));
    }
    div()
        .id(WORK_PANEL_CONTENT_ID)
        .debug_selector(|| WORK_PANEL_CONTENT_ID.to_string())
        .flex()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .p(px(WORK_PANEL_BODY_PADDING))
}
