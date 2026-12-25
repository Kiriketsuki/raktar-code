//! Top bar strip of the main window. Spec 08 B9 to B11.

use std::rc::Rc;

use gpui::{
    AnyElement, AnyWindowHandle, App, Div, FocusHandle, Global, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, Point, Role, StatefulInteractiveElement,
    Styled, Window, WindowControlArea, div, px, rgb,
};

use crate::a11y_label::as_accessible_label;
use crate::control_look::{
    ControlLook, apply_control_look, remove_window_focus_state, with_sign_control_hint,
};
use crate::control_look_rule::FocusOrigin;
use crate::letter_tile::{LetterTile, letter_tile};
use crate::route_view::TopBarContent;
use crate::texts;
use crate::theme::{
    LETTER_TILE_FONT_SIZE, LETTER_TILE_FOREGROUND, LETTER_TILE_RADIUS, LETTER_TILE_SIZE,
    TOP_BAR_GAP, TOP_BAR_HEIGHT, TOP_BAR_TEXT_SIZE, Theme, WINDOW_CONTROL_FONT_SIZE,
    WINDOW_CONTROL_WIDTH, letter_tile_color,
};
use crate::top_bar_rule::{
    TOP_BAR_DOUBLE_CLICK_COUNT, TopBarDoubleClickAction, TopBarPlatform,
    exceeds_window_drag_threshold, starts_window_move_on_press, top_bar_double_click_action,
};

pub const TOP_BAR_THREAD_TITLE_ID: &str = "top-bar-thread-title";
const TOP_BAR_DRAG_ID: &str = "top-bar-drag";
const TOP_BAR_SINGLE_CLICK_COUNT: usize = 1;

/// Minimum free drag strip width so a narrow window can still be moved or maximized.
pub const TOP_BAR_FREE_DRAG_MIN_WIDTH: f32 = 64.0;
pub const TOP_BAR_FREE_DRAG_ID: &str = "top-bar-free-drag";
pub const TOP_BAR_PROJECT_DRAG_ID: &str = "top-bar-project-drag";
const TOP_BAR_TITLE_SLOT_ID: &str = "top-bar-title-slot";

#[derive(Clone, Copy)]
enum WindowControlAction {
    Minimize,
    Maximize,
    Close,
}

#[derive(Default)]
struct TopBarDragPress(Option<(AnyWindowHandle, Point<Pixels>)>);

impl Global for TopBarDragPress {}

/// Focus handles of the three window buttons for keyboard reach.
pub struct TopBarFocus<'a> {
    pub minimize: &'a FocusHandle,
    pub maximize: &'a FocusHandle,
    pub close: &'a FocusHandle,
    pub origin: FocusOrigin,
}

/// Content and custom title slot for the middle section of the top bar.
pub struct TopBarMiddle<'a> {
    pub content: &'a TopBarContent,
    pub title_slot: Option<AnyElement>,
}

/// Pointer handlers and overlay state for the free space of the top bar.
pub struct TopBarActions<D, C> {
    pub overlay_open: bool,
    pub drag_press: D,
    pub double_click: C,
}

/// Render the top bar for the current platform with the title outside the drag area.
pub fn render_top_bar(
    theme: &Theme,
    show_window_buttons: bool,
    focus: &TopBarFocus<'_>,
    leading: impl IntoElement,
    middle: TopBarMiddle<'_>,
    drag_press: impl Fn(&mut Window) + 'static,
    double_click: impl Fn(TopBarDoubleClickAction, &mut Window) + 'static,
) -> Div {
    let actions = TopBarActions {
        overlay_open: false,
        drag_press,
        double_click,
    };
    render_top_bar_for_platform(
        TopBarPlatform::current(),
        theme,
        show_window_buttons,
        focus,
        leading,
        middle,
        actions,
    )
}

/// Render the top bar for an explicit platform so tests can check every branch.
pub fn render_top_bar_for_platform<D, C>(
    platform: TopBarPlatform,
    theme: &Theme,
    show_window_buttons: bool,
    focus: &TopBarFocus<'_>,
    leading: impl IntoElement,
    middle: TopBarMiddle<'_>,
    actions: TopBarActions<D, C>,
) -> Div
where
    D: Fn(&mut Window) + 'static,
    C: Fn(TopBarDoubleClickAction, &mut Window) + 'static,
{
    let actions = Rc::new(actions);
    let middle = render_top_bar_middle(platform, theme, middle, actions);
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

fn render_top_bar_middle<D, C>(
    platform: TopBarPlatform,
    theme: &Theme,
    middle: TopBarMiddle<'_>,
    actions: Rc<TopBarActions<D, C>>,
) -> impl IntoElement
where
    D: Fn(&mut Window) + 'static,
    C: Fn(TopBarDoubleClickAction, &mut Window) + 'static,
{
    let overlay_open = actions.overlay_open;
    let title_element = middle.title_slot.or_else(|| {
        middle
            .content
            .thread_title
            .as_deref()
            .map(|text| default_title_slot(text, theme.palette.foreground, overlay_open))
    });
    let mut strip = div()
        .id(TOP_BAR_DRAG_ID)
        .debug_selector(|| TOP_BAR_DRAG_ID.to_string())
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.0))
        .h_full();
    if let Some(project_title) = middle.content.project_title.as_deref() {
        strip = strip.child(render_project_drag_prefix(
            platform,
            theme,
            project_title,
            title_element.is_some(),
            Rc::clone(&actions),
        ));
    }
    if let Some(title) = title_element {
        strip = strip.child(
            div()
                .id(TOP_BAR_TITLE_SLOT_ID)
                .debug_selector(|| TOP_BAR_TITLE_SLOT_ID.to_string())
                .flex()
                .items_center()
                .min_w(px(0.0))
                .h_full()
                .overflow_hidden()
                .child(title),
        );
    }
    strip.child(render_free_drag_area(platform, actions))
}

fn render_project_drag_prefix<D, C>(
    platform: TopBarPlatform,
    theme: &Theme,
    project_title: &str,
    has_title: bool,
    actions: Rc<TopBarActions<D, C>>,
) -> impl IntoElement
where
    D: Fn(&mut Window) + 'static,
    C: Fn(TopBarDoubleClickAction, &mut Window) + 'static,
{
    let mut prefix = div()
        .id(TOP_BAR_PROJECT_DRAG_ID)
        .debug_selector(|| TOP_BAR_PROJECT_DRAG_ID.to_string())
        .flex()
        .flex_row()
        .items_center()
        .flex_none()
        .gap(px(TOP_BAR_GAP))
        .pr(px(if has_title { TOP_BAR_GAP } else { 0.0 }))
        .h_full();
    if !actions.overlay_open {
        prefix = prefix.window_control_area(WindowControlArea::Drag);
    }
    let move_actions = Rc::clone(&actions);
    prefix = prefix
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            handle_top_bar_mouse_down(
                platform,
                event.click_count,
                event.position,
                window,
                cx,
                &actions,
            );
        })
        .on_mouse_move(move |event, window, cx| {
            handle_top_bar_mouse_move(event, window, cx, &move_actions);
        })
        .on_mouse_up(MouseButton::Left, |_, window, cx| {
            clear_top_bar_drag_press(window.window_handle(), cx);
        })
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

fn render_free_drag_area<D, C>(
    platform: TopBarPlatform,
    actions: Rc<TopBarActions<D, C>>,
) -> impl IntoElement
where
    D: Fn(&mut Window) + 'static,
    C: Fn(TopBarDoubleClickAction, &mut Window) + 'static,
{
    let mut free = div()
        .id(TOP_BAR_FREE_DRAG_ID)
        .debug_selector(|| TOP_BAR_FREE_DRAG_ID.to_string())
        .flex_1()
        .min_w(px(TOP_BAR_FREE_DRAG_MIN_WIDTH))
        .h_full();
    if !actions.overlay_open {
        free = free.window_control_area(WindowControlArea::Drag);
    }
    let move_actions = Rc::clone(&actions);
    free.on_mouse_down(MouseButton::Left, move |event, window, cx| {
        handle_top_bar_mouse_down(
            platform,
            event.click_count,
            event.position,
            window,
            cx,
            &actions,
        );
    })
    .on_mouse_move(move |event, window, cx| {
        handle_top_bar_mouse_move(event, window, cx, &move_actions);
    })
    .on_mouse_up(MouseButton::Left, |_, window, cx| {
        clear_top_bar_drag_press(window.window_handle(), cx);
    })
}

/// Build the drag and double click handlers used by the main window top bar.
pub fn main_window_top_bar_actions(
    overlay_open: bool,
) -> TopBarActions<
    impl Fn(&mut Window) + 'static,
    impl Fn(TopBarDoubleClickAction, &mut Window) + 'static,
> {
    let start_move = !overlay_open;
    TopBarActions {
        overlay_open,
        drag_press: move |window: &mut Window| {
            if start_move {
                window.start_window_move();
            }
        },
        double_click: move |action, window: &mut Window| {
            if start_move {
                apply_top_bar_double_click(action, window);
            }
        },
    }
}

/// Run the platform action for a double click on free top bar space.
pub fn apply_top_bar_double_click(action: TopBarDoubleClickAction, window: &mut Window) {
    match action {
        TopBarDoubleClickAction::SystemHandled => {}
        TopBarDoubleClickAction::MacOsTitlebarAction => window.titlebar_double_click(),
        TopBarDoubleClickAction::ZoomWindow => window.zoom_window(),
    }
}

fn handle_top_bar_mouse_down<D, C>(
    platform: TopBarPlatform,
    click_count: usize,
    position: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
    actions: &TopBarActions<D, C>,
) where
    D: Fn(&mut Window) + 'static,
    C: Fn(TopBarDoubleClickAction, &mut Window) + 'static,
{
    let handle = window.window_handle();
    if click_count == TOP_BAR_DOUBLE_CLICK_COUNT {
        clear_top_bar_drag_press(handle, cx);
        match top_bar_double_click_action(platform, click_count, true, actions.overlay_open) {
            Some(TopBarDoubleClickAction::SystemHandled) | None => {}
            Some(action) => {
                (actions.double_click)(action, window);
                cx.stop_propagation();
            }
        }
    } else if click_count == TOP_BAR_SINGLE_CLICK_COUNT {
        if starts_window_move_on_press(platform) {
            clear_top_bar_drag_press(handle, cx);
            (actions.drag_press)(window);
        } else if !actions.overlay_open {
            cx.set_global(TopBarDragPress(Some((handle, position))));
        } else {
            clear_top_bar_drag_press(handle, cx);
        }
    } else {
        clear_top_bar_drag_press(handle, cx);
    }
}

fn handle_top_bar_mouse_move<D, C>(
    event: &MouseMoveEvent,
    window: &mut Window,
    cx: &mut App,
    actions: &TopBarActions<D, C>,
) where
    D: Fn(&mut Window) + 'static,
    C: Fn(TopBarDoubleClickAction, &mut Window) + 'static,
{
    let handle = window.window_handle();
    if actions.overlay_open || event.pressed_button != Some(MouseButton::Left) {
        clear_top_bar_drag_press(handle, cx);
        return;
    }
    let Some((press_handle, origin)) = cx.try_global::<TopBarDragPress>().and_then(|state| state.0)
    else {
        return;
    };
    if press_handle != handle {
        return;
    }
    let dx = (event.position.x - origin.x).as_f32();
    let dy = (event.position.y - origin.y).as_f32();
    if exceeds_window_drag_threshold(dx, dy) {
        clear_top_bar_drag_press(handle, cx);
        (actions.drag_press)(window);
    }
}

fn clear_top_bar_drag_press(handle: AnyWindowHandle, cx: &mut App) {
    let matches_window = cx
        .try_global::<TopBarDragPress>()
        .and_then(|state| state.0)
        .is_some_and(|(press_handle, _)| press_handle == handle);
    if matches_window {
        cx.set_global(TopBarDragPress(None));
    }
}

/// Render the project icon, display title, separator and thread title of B20.
pub fn render_top_bar_content(theme: &Theme, content: &TopBarContent, overlay_open: bool) -> Div {
    let row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(TOP_BAR_GAP))
        .h_full();
    let title_element = content
        .thread_title
        .as_deref()
        .map(|text| default_title_slot(text, theme.palette.foreground, overlay_open));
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

fn default_title_slot(text: &str, color: u32, overlay_open: bool) -> AnyElement {
    let label = text.to_string();
    let mut title = div()
        .id(TOP_BAR_THREAD_TITLE_ID)
        .debug_selector(|| TOP_BAR_THREAD_TITLE_ID.to_string())
        .flex()
        .items_center()
        .h_full()
        .text_size(px(TOP_BAR_TEXT_SIZE))
        .text_color(rgb(color))
        .child(label);
    if !overlay_open {
        title = title
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    }
    title.into_any_element()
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
    let name = div()
        .id("top-bar-project-name")
        .debug_selector(|| "top-bar-project-name".to_string());
    as_accessible_label(name, label.clone())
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
    let button = with_sign_control_hint(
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
            .text_size(px(WINDOW_CONTROL_FONT_SIZE))
            .text_color(rgb(theme.palette.foreground))
            .on_click(move |event, window, cx| {
                if applies_control_click(cfg!(target_os = "windows"), event.is_keyboard()) {
                    apply_control_action(action, window, cx);
                }
            })
            .child(symbol),
        id,
        label,
        None,
        Some(focus),
        true,
    );
    apply_control_look(
        button,
        Some(focus),
        ControlLook::borderless_button(theme.palette, origin, true),
    )
}

fn applies_control_click(platform_windows: bool, click_is_keyboard: bool) -> bool {
    !platform_windows || click_is_keyboard
}

fn apply_control_action(action: WindowControlAction, window: &mut Window, cx: &mut App) {
    match action {
        WindowControlAction::Minimize => window.minimize_window(),
        WindowControlAction::Maximize => window.zoom_window(),
        WindowControlAction::Close => {
            remove_window_focus_state(window.window_handle(), cx);
            window.remove_window();
        }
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
