//! Top bar strip of the main window. Spec 08 B9 to B11.

use std::rc::Rc;

use gpui::{
    AnyElement, Div, FocusHandle, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Role, StatefulInteractiveElement, Styled, Window, WindowControlArea, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look};
use crate::control_look_rule::FocusOrigin;
use crate::letter_tile::{LetterTile, letter_tile};
use crate::route_view::TopBarContent;
use crate::texts;
use crate::theme::{
    LETTER_TILE_FONT_SIZE, LETTER_TILE_FOREGROUND, LETTER_TILE_RADIUS, LETTER_TILE_SIZE,
    TOP_BAR_GAP, TOP_BAR_HEIGHT, TOP_BAR_TEXT_SIZE, Theme, WINDOW_CONTROL_FONT_SIZE,
    WINDOW_CONTROL_WIDTH, letter_tile_color,
};

/// Minimum free drag strip width so a narrow window can still be moved or maximized.
pub const TOP_BAR_FREE_DRAG_MIN_WIDTH: f32 = 64.0;
pub const TOP_BAR_FREE_DRAG_ID: &str = "top-bar-free-drag";
const TOP_BAR_PROJECT_DRAG_ID: &str = "top-bar-project-drag";
const TOP_BAR_TITLE_SLOT_ID: &str = "top-bar-title-slot";

#[derive(Clone, Copy)]
enum WindowControlAction {
    Minimize,
    Maximize,
    Close,
}

/// Focus handles of the three window buttons for keyboard reach.
pub struct TopBarFocus<'a> {
    pub minimize: &'a FocusHandle,
    pub maximize: &'a FocusHandle,
    pub close: &'a FocusHandle,
    pub origin: FocusOrigin,
}

/// Content and overlay state for the middle section of the top bar.
pub struct TopBarMiddle<'a> {
    pub content: &'a TopBarContent,
    pub title_slot: Option<AnyElement>,
    pub overlay_open: bool,
}

/// Render the top bar with the thread title kept outside the window drag area.
pub fn render_top_bar(
    theme: &Theme,
    show_window_buttons: bool,
    focus: &TopBarFocus<'_>,
    leading: impl IntoElement,
    middle: TopBarMiddle<'_>,
    drag_press: impl Fn(&mut Window) + 'static,
) -> Div {
    let drag_press = Rc::new(drag_press);
    let middle = render_top_bar_middle(
        theme,
        middle.overlay_open,
        middle.content,
        middle.title_slot,
        drag_press,
    );
    let bar = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .w_full()
        .h(px(TOP_BAR_HEIGHT))
        .bg(rgb(theme.palette.panel))
        .border_b_1()
        .border_color(rgb(theme.palette.border))
        .child(leading)
        .child(middle);
    if show_window_buttons {
        window_buttons(bar, theme, focus)
    } else {
        bar
    }
}

fn render_top_bar_middle(
    theme: &Theme,
    overlay_open: bool,
    content: &TopBarContent,
    title_slot: Option<AnyElement>,
    drag_press: Rc<dyn Fn(&mut Window)>,
) -> Div {
    let title_element = title_slot.or_else(|| {
        content
            .thread_title
            .as_deref()
            .map(|text| top_bar_text(text, theme.palette.foreground).into_any_element())
    });
    let mut strip = div()
        .id("top-bar-drag")
        .debug_selector(|| "top-bar-drag".to_string())
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h_full();
    if let Some(project_title) = content.project_title.as_deref() {
        strip = strip.child(render_project_drag_prefix(
            theme,
            overlay_open,
            project_title,
            title_element.is_some(),
            Rc::clone(&drag_press),
        ));
    }
    if let Some(title) = title_element {
        strip = strip.child(
            div()
                .id(TOP_BAR_TITLE_SLOT_ID)
                .debug_selector(|| TOP_BAR_TITLE_SLOT_ID.to_string())
                .flex()
                .items_center()
                .flex_shrink()
                .min_w(px(0.0))
                .h_full()
                .overflow_hidden()
                .child(title),
        );
    }
    strip.child(render_free_drag_area(overlay_open, drag_press))
}

fn render_project_drag_prefix(
    theme: &Theme,
    overlay_open: bool,
    project_title: &str,
    has_title: bool,
    drag_press: Rc<dyn Fn(&mut Window)>,
) -> impl IntoElement {
    let mut prefix = div()
        .id(TOP_BAR_PROJECT_DRAG_ID)
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(TOP_BAR_GAP))
        .pr(px(if has_title { TOP_BAR_GAP } else { 0.0 }))
        .h_full();
    if !overlay_open {
        prefix = prefix.window_control_area(WindowControlArea::Drag);
    }
    prefix = prefix
        .on_mouse_down(MouseButton::Left, move |_, window, _| drag_press(window))
        .child(letter_tile_view(&letter_tile(project_title)))
        .child(project_name_text(project_title, theme.palette.foreground));
    if has_title {
        prefix = prefix.child(top_bar_text(
            texts::TOP_BAR_SEPARATOR,
            theme.palette.muted_foreground,
        ));
    }
    prefix
}

fn render_free_drag_area(
    overlay_open: bool,
    drag_press: Rc<dyn Fn(&mut Window)>,
) -> impl IntoElement {
    let mut free = div()
        .id(TOP_BAR_FREE_DRAG_ID)
        .debug_selector(|| TOP_BAR_FREE_DRAG_ID.to_string())
        .flex_1()
        .min_w(px(TOP_BAR_FREE_DRAG_MIN_WIDTH))
        .h_full();
    if !overlay_open {
        free = free.window_control_area(WindowControlArea::Drag);
    }
    free.on_mouse_down(MouseButton::Left, move |_, window, _| drag_press(window))
}

/// Render the project icon, display title, separator and thread title of B20.
pub fn render_top_bar_content(theme: &Theme, content: &TopBarContent) -> Div {
    render_top_bar_content_with_title(theme, content, None)
}

/// Render top bar content with an optional custom thread title element (spec 11 B1 to B6).
pub fn render_top_bar_content_with_title(
    theme: &Theme,
    content: &TopBarContent,
    title_slot: Option<AnyElement>,
) -> Div {
    let row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(TOP_BAR_GAP))
        .h_full();
    let title_element = title_slot.or_else(|| {
        content
            .thread_title
            .as_deref()
            .map(|text| top_bar_text(text, theme.palette.foreground).into_any_element())
    });
    match (content.project_title.as_deref(), title_element) {
        (Some(project_title), Some(title_element)) => row
            .child(letter_tile_view(&letter_tile(project_title)))
            .child(project_name_text(project_title, theme.palette.foreground))
            .child(top_bar_text(
                texts::TOP_BAR_SEPARATOR,
                theme.palette.muted_foreground,
            ))
            .child(title_element),
        (Some(project_title), None) => row
            .child(letter_tile_view(&letter_tile(project_title)))
            .child(project_name_text(project_title, theme.palette.foreground)),
        (None, Some(title_element)) => row.child(title_element),
        (None, None) => row,
    }
}

// The tile adds no screen reader node. The project title stands beside it. Spec 07 B40.
fn letter_tile_view(tile: &LetterTile) -> Div {
    let color = letter_tile_color(tile.color_index);
    let signs = tile.signs.clone();
    div()
        .debug_selector(move || format!("top-bar-letter-tile-{signs}"))
        .flex()
        .items_center()
        .justify_center()
        .size(px(LETTER_TILE_SIZE))
        .rounded(px(LETTER_TILE_RADIUS))
        .bg(rgb(color))
        .text_size(px(LETTER_TILE_FONT_SIZE))
        .text_color(rgb(LETTER_TILE_FOREGROUND))
        .child(tile.signs.clone())
}

fn project_name_text(text: &str, color: u32) -> impl IntoElement {
    let label = text.to_string();
    div()
        .id("top-bar-project-name")
        .debug_selector(|| "top-bar-project-name".to_string())
        .role(Role::Label)
        .aria_value(label.clone())
        .text_size(px(TOP_BAR_TEXT_SIZE))
        .text_color(rgb(color))
        .child(label)
}

fn top_bar_text(text: &str, color: u32) -> Div {
    div()
        .text_size(px(TOP_BAR_TEXT_SIZE))
        .text_color(rgb(color))
        .child(text.to_string())
}

fn window_buttons(bar: Div, theme: &Theme, focus: &TopBarFocus<'_>) -> Div {
    bar.child(control_button(
        theme,
        "window-minimize",
        texts::WINDOW_MINIMIZE_SYMBOL,
        texts::WINDOW_MINIMIZE_LABEL,
        WindowControlArea::Min,
        focus.minimize,
        focus.origin,
        WindowControlAction::Minimize,
    ))
    .child(control_button(
        theme,
        "window-maximize",
        texts::WINDOW_MAXIMIZE_SYMBOL,
        texts::WINDOW_MAXIMIZE_LABEL,
        WindowControlArea::Max,
        focus.maximize,
        focus.origin,
        WindowControlAction::Maximize,
    ))
    .child(control_button(
        theme,
        "window-close",
        texts::WINDOW_CLOSE_SYMBOL,
        texts::WINDOW_CLOSE_LABEL,
        WindowControlArea::Close,
        focus.close,
        focus.origin,
        WindowControlAction::Close,
    ))
}

#[allow(clippy::too_many_arguments)]
fn control_button(
    theme: &Theme,
    id: &'static str,
    symbol: &'static str,
    label: &'static str,
    area: WindowControlArea,
    focus: &FocusHandle,
    origin: FocusOrigin,
    action: WindowControlAction,
) -> impl IntoElement {
    apply_control_look(
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .flex()
            .items_center()
            .justify_center()
            .w(px(WINDOW_CONTROL_WIDTH))
            .h_full()
            .window_control_area(area)
            .role(Role::Button)
            .aria_label(label)
            .text_size(px(WINDOW_CONTROL_FONT_SIZE))
            .text_color(rgb(theme.palette.foreground))
            .on_click(move |event, window, _| {
                if applies_control_click(cfg!(target_os = "windows"), event.is_keyboard()) {
                    apply_control_action(action, window);
                }
            })
            .child(symbol),
        Some(focus),
        ControlLook::borderless_button(theme.palette, origin, true),
    )
}

fn applies_control_click(platform_windows: bool, click_is_keyboard: bool) -> bool {
    !platform_windows || click_is_keyboard
}

fn apply_control_action(action: WindowControlAction, window: &mut Window) {
    match action {
        WindowControlAction::Minimize => window.minimize_window(),
        WindowControlAction::Maximize => window.zoom_window(),
        WindowControlAction::Close => window.remove_window(),
    }
}

#[cfg(test)]
mod tests {
    use super::applies_control_click;

    #[test]
    fn b10_windows_window_control_clicks_use_the_keyboard_path_only() {
        assert!(!applies_control_click(true, false));
        assert!(applies_control_click(true, true));
        assert!(applies_control_click(false, false));
        assert!(applies_control_click(false, true));
    }
}
