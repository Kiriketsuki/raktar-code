//! Shared GPUI hint layer and control helper for sign-only controls. Spec 08 B65.

use std::collections::{HashMap, HashSet};

use gpui::{
    AnyElement, AnyWindowHandle, App, AvailableSpace, Bounds, DispatchPhase, Div, Element,
    EntityId, FocusHandle, Global, GlobalElementId, InspectorElementId, InteractiveElement,
    IntoElement, KeyDownEvent, LayoutId, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels,
    Position, ScrollEvent, SharedString, Stateful, StatefulInteractiveElement, Styled, Task,
    Window, canvas, deferred, div, point, px, rgb,
};

use crate::control_hint_rule::{
    ControlHintState, HintPoint, HintRect, HintSize, HintStep, HintTarget, TimerEffect,
    place_hint_rect, sign_control_hint_text,
};
use crate::control_look::window_focus_origin;
use crate::control_look_rule::FocusOrigin;
use crate::theme::{CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY, palette_for};

pub const CONTROL_HINT_SELECTOR: &str = "control-hint";
const HINT_LAYER_PRIORITY: usize = 200;

#[derive(Clone)]
struct RegisteredHintControl {
    id: String,
    text: String,
    focus: Option<FocusHandle>,
    anchor: HintRect,
    owner_view: EntityId,
}

#[derive(Default)]
struct WindowHintState {
    state: ControlHintState,
    controls: HashMap<String, RegisteredHintControl>,
    prepainted_views: HashSet<EntityId>,
    seen_in_prepaint: HashSet<String>,
    painted_ids: HashSet<String>,
    pointer_seen: bool,
    hovered_control: Option<(String, String)>,
    last_focus: Option<(FocusHandle, FocusOrigin)>,
    timer: Option<Task<()>>,
}

#[derive(Default)]
struct ControlHintGlobal {
    windows: HashMap<AnyWindowHandle, WindowHintState>,
}

impl Global for ControlHintGlobal {}

/// Attach screen reader name and shared hint to a sign-only control.
/// The hint always derives from the screen reader name so they never differ.
pub fn with_sign_control_hint(
    mut element: Stateful<Div>,
    id: impl Into<String>,
    screen_reader_name: impl Into<SharedString>,
    shortcut: Option<String>,
    focus: Option<&FocusHandle>,
    enabled: bool,
) -> Stateful<Div> {
    let name: SharedString = screen_reader_name.into();
    let hint_text = sign_control_hint_text(name.as_ref(), shortcut.as_deref());
    element = element.aria_label(name);
    if enabled
        && shortcut
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty())
    {
        element = element.aria_description(hint_text.clone());
    }
    with_control_hint(element, id, hint_text, focus, enabled)
}

/// Attach the shared pointer and keyboard hint layer to any interactive control.
pub fn with_control_hint(
    mut element: Stateful<Div>,
    id: impl Into<String>,
    hint_text: impl Into<String>,
    focus: Option<&FocusHandle>,
    enabled: bool,
) -> Stateful<Div> {
    let id = id.into();
    let text = hint_text.into();
    let hover_id = id.clone();
    let hover_text = text.clone();
    let focus_handle = enabled.then(|| focus.cloned()).flatten();
    element.style().position.get_or_insert(Position::Relative);
    element
        .on_hover(move |hovered, window, cx| {
            on_control_hover(&hover_id, &hover_text, *hovered, window, cx);
        })
        .child(hint_bounds_probe(id, text, focus_handle))
}

/// Read the currently visible control hint text for a window.
pub fn active_control_hint_text(window: &Window, cx: &App) -> Option<String> {
    let key = window.window_handle();
    cx.try_global::<ControlHintGlobal>()
        .and_then(|global| global.windows.get(&key))
        .and_then(|win| win.state.shown())
        .map(|hint| hint.text.clone())
}

/// Read the currently visible control hint target id for a window.
pub fn active_control_hint_id(window: &Window, cx: &App) -> Option<String> {
    let key = window.window_handle();
    cx.try_global::<ControlHintGlobal>()
        .and_then(|global| global.windows.get(&key))
        .and_then(|win| win.state.shown())
        .map(|hint| hint.id.clone())
}

/// Report whether a window currently holds a pending hover timer for a hint.
pub fn has_pending_control_hint_timer(window: &Window, cx: &App) -> bool {
    let key = window.window_handle();
    cx.try_global::<ControlHintGlobal>()
        .and_then(|global| global.windows.get(&key))
        .is_some_and(|win| win.state.has_pending_timer() || win.timer.is_some())
}

/// List the ids and hint texts of all hint-registered controls rendered in the last frame.
pub fn registered_control_hints(window: &Window, cx: &App) -> Vec<(String, String)> {
    let key = window.window_handle();
    cx.try_global::<ControlHintGlobal>()
        .and_then(|global| global.windows.get(&key))
        .map(|win| {
            win.controls
                .values()
                .map(|item| (item.id.clone(), item.text.clone()))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn remove_window_hint_state(window: AnyWindowHandle, cx: &mut App) {
    if cx.try_global::<ControlHintGlobal>().is_some() {
        cx.global_mut::<ControlHintGlobal>().windows.remove(&window);
    }
}

pub(crate) fn prune_closed_window_hint_states(cx: &mut App) {
    if cx.try_global::<ControlHintGlobal>().is_none() {
        return;
    }
    let live = cx.windows();
    cx.global_mut::<ControlHintGlobal>()
        .windows
        .retain(|handle, _| live.contains(handle));
}

pub(crate) fn on_window_hint_activation(window: &mut Window, cx: &mut App) {
    ensure_hint_global(cx);
    let key = window.window_handle();
    let current_focus = current_focus_pair(window, cx);
    let active = window.is_window_active();
    let step = {
        let win = cx
            .global_mut::<ControlHintGlobal>()
            .windows
            .entry(key)
            .or_default();
        win.last_focus = current_focus;
        if active {
            return;
        }
        win.pointer_seen = false;
        win.timer = None;
        win.state.on_window_deactivated()
    };
    apply_hint_step(step, window, cx);
}

pub(crate) fn dismiss_window_hints(window: &mut Window, cx: &mut App) {
    apply_window_step(window, cx, ControlHintState::on_press);
}

pub(crate) fn dismiss_all_window_hints(cx: &mut App) {
    if cx.try_global::<ControlHintGlobal>().is_none() {
        return;
    }
    for win in cx.global_mut::<ControlHintGlobal>().windows.values_mut() {
        let step = win.state.on_press();
        if matches!(step.timer, TimerEffect::Cancel) {
            win.timer = None;
        }
    }
}

pub(crate) fn handle_window_hint_key(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if event.keystroke.modifiers.modified() {
        return;
    }
    match event.keystroke.key.as_str() {
        "escape" => apply_window_step(window, cx, ControlHintState::on_escape),
        "enter" | "space" | " " => apply_window_step(window, cx, ControlHintState::on_press),
        _ => {}
    }
}

pub(crate) fn hint_frame_reset_element() -> AnyElement {
    HintFrameResetElement.into_any_element()
}

pub(crate) fn hint_overlay_element() -> AnyElement {
    deferred(ControlHintLayerElement)
        .with_priority(HINT_LAYER_PRIORITY)
        .into_any_element()
}

fn hint_bounds_probe(id: String, text: String, focus: Option<FocusHandle>) -> AnyElement {
    let paint_id = id.clone();
    canvas(
        move |bounds, window, cx| {
            register_rendered_control(id.clone(), text.clone(), focus.clone(), bounds, window, cx);
        },
        move |_, _, window, cx| {
            record_painted_control(&paint_id, window, cx);
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

fn register_rendered_control(
    id: String,
    text: String,
    focus: Option<FocusHandle>,
    bounds: Bounds<Pixels>,
    window: &Window,
    cx: &mut App,
) {
    ensure_hint_global(cx);
    let anchor = rect_from_bounds(bounds);
    let owner_view = window.current_view();
    let key = window.window_handle();
    let win = cx
        .global_mut::<ControlHintGlobal>()
        .windows
        .entry(key)
        .or_default();
    win.prepainted_views.insert(owner_view);
    win.seen_in_prepaint.insert(id.clone());
    win.controls.insert(
        id.clone(),
        RegisteredHintControl {
            id,
            text,
            focus,
            anchor,
            owner_view,
        },
    );
}

fn record_painted_control(id: &str, window: &Window, cx: &mut App) {
    if cx.try_global::<ControlHintGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    if let Some(win) = cx.global_mut::<ControlHintGlobal>().windows.get_mut(&key) {
        win.painted_ids.insert(id.to_string());
    }
}

fn on_control_hover(id: &str, text: &str, hovered: bool, window: &mut Window, cx: &mut App) {
    ensure_hint_global(cx);
    let key = window.window_handle();
    let active = window.is_window_active();
    let pointer = HintPoint {
        x: window.mouse_position().x.as_f32(),
        y: window.mouse_position().y.as_f32(),
    };
    let step = {
        let win = cx
            .global_mut::<ControlHintGlobal>()
            .windows
            .entry(key)
            .or_default();
        update_hovered_control(win, id, text, hovered);
        if !active {
            win.pointer_seen = false;
            win.timer = None;
            win.state.on_window_deactivated()
        } else if !win.pointer_seen {
            return;
        } else if hovered {
            let anchor = win
                .controls
                .get(id)
                .map(|item| item.anchor)
                .unwrap_or_default();
            let target = HintTarget {
                id: id.to_string(),
                text: text.to_string(),
                anchor,
            };
            win.state.on_pointer_enter(target, Some(pointer))
        } else {
            win.state.on_pointer_leave(id)
        }
    };
    apply_hint_step(step, window, cx);
}

fn update_hovered_control(win: &mut WindowHintState, id: &str, text: &str, hovered: bool) {
    if hovered {
        win.hovered_control = Some((id.to_string(), text.to_string()));
    } else if win
        .hovered_control
        .as_ref()
        .is_some_and(|(item_id, _)| item_id == id)
    {
        win.hovered_control = None;
    }
}

fn on_window_pointer_move(pointer: HintPoint, window: &mut Window, cx: &mut App) {
    ensure_hint_global(cx);
    let key = window.window_handle();
    let active = window.is_window_active();
    let step = {
        let win = cx
            .global_mut::<ControlHintGlobal>()
            .windows
            .entry(key)
            .or_default();
        if !active {
            win.pointer_seen = false;
            win.timer = None;
            win.state.on_window_deactivated()
        } else if !win.pointer_seen {
            win.pointer_seen = true;
            if let Some((id, text)) = win.hovered_control.clone()
                && let Some(item) = win.controls.get(&id)
                && rect_contains(item.anchor, pointer)
            {
                let target = HintTarget {
                    id,
                    text,
                    anchor: item.anchor,
                };
                win.state.on_pointer_enter(target, Some(pointer))
            } else {
                win.state.on_pointer_move(pointer)
            }
        } else {
            win.state.on_pointer_move(pointer)
        }
    };
    apply_hint_step(step, window, cx);
}

fn rect_contains(rect: HintRect, point: HintPoint) -> bool {
    point.x >= rect.x
        && point.x <= rect.x + rect.width
        && point.y >= rect.y
        && point.y <= rect.y + rect.height
}

fn apply_window_step(
    window: &mut Window,
    cx: &mut App,
    mutate: impl FnOnce(&mut ControlHintState) -> HintStep,
) {
    if cx.try_global::<ControlHintGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    let step = {
        let Some(win) = cx.global_mut::<ControlHintGlobal>().windows.get_mut(&key) else {
            return;
        };
        mutate(&mut win.state)
    };
    apply_hint_step(step, window, cx);
}

fn apply_hint_step(step: HintStep, window: &mut Window, cx: &mut App) {
    let key = window.window_handle();
    match step.timer {
        TimerEffect::Keep => {}
        TimerEffect::Cancel => {
            if let Some(win) = cx.global_mut::<ControlHintGlobal>().windows.get_mut(&key) {
                win.timer = None;
            }
        }
        TimerEffect::Start { generation, delay } => {
            let task = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(delay).await;
                let _ = cx.update(|window, cx| {
                    on_hint_timer_fired(generation, window, cx);
                });
            });
            if let Some(win) = cx.global_mut::<ControlHintGlobal>().windows.get_mut(&key) {
                win.timer = Some(task);
            }
        }
    }
    if step.changed {
        window.refresh();
    }
}

fn on_hint_timer_fired(generation: u64, window: &mut Window, cx: &mut App) {
    if cx.try_global::<ControlHintGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    if !window.is_window_active() {
        let step = {
            let Some(win) = cx.global_mut::<ControlHintGlobal>().windows.get_mut(&key) else {
                return;
            };
            win.pointer_seen = false;
            win.timer = None;
            win.state.on_window_deactivated()
        };
        apply_hint_step(step, window, cx);
        return;
    }
    let shown = {
        let Some(win) = cx.global_mut::<ControlHintGlobal>().windows.get_mut(&key) else {
            return;
        };
        let fired = win.state.on_timer_fired(generation);
        if fired {
            win.timer = None;
        }
        fired
    };
    if shown {
        window.refresh();
    }
}

fn current_focus_pair(window: &Window, cx: &App) -> Option<(FocusHandle, FocusOrigin)> {
    let origin = window_focus_origin(window, cx);
    window.focused(cx).map(|handle| (handle, origin))
}

fn reconcile_frame_hints(window: &mut Window, cx: &mut App) -> Option<(String, HintRect)> {
    ensure_hint_global(cx);
    let key = window.window_handle();
    let current_focus = current_focus_pair(window, cx);
    let active = window.is_window_active();
    let win = cx
        .global_mut::<ControlHintGlobal>()
        .windows
        .entry(key)
        .or_default();
    prune_stale_prepaint_controls(win, window);
    let present = collect_hint_targets(win);
    if !active {
        win.last_focus = current_focus;
        win.pointer_seen = false;
        win.timer = None;
        let _ = win.state.on_window_deactivated();
        return None;
    }
    let mut cancel = matches!(
        win.state.reconcile_controls(&present).timer,
        TimerEffect::Cancel
    );
    let focus_step = reconcile_focus_hint(win, current_focus);
    if matches!(focus_step.timer, TimerEffect::Cancel) {
        cancel = true;
    }
    if cancel {
        win.timer = None;
    }
    win.state
        .shown()
        .map(|hint| (hint.text.clone(), hint.anchor))
}

fn prune_stale_prepaint_controls(win: &mut WindowHintState, window: &Window) {
    let prepainted = &win.prepainted_views;
    let seen = &win.seen_in_prepaint;
    win.controls.retain(|id, item| {
        let focus_gone = item
            .focus
            .as_ref()
            .is_some_and(|handle| !handle.is_rendered(window));
        !focus_gone && (!prepainted.contains(&item.owner_view) || seen.contains(id))
    });
}

fn collect_hint_targets(win: &WindowHintState) -> Vec<HintTarget> {
    win.controls
        .values()
        .map(|item| HintTarget {
            id: item.id.clone(),
            text: item.text.clone(),
            anchor: item.anchor,
        })
        .collect()
}

fn reconcile_focus_hint(
    win: &mut WindowHintState,
    current_focus: Option<(FocusHandle, FocusOrigin)>,
) -> HintStep {
    if win.last_focus == current_focus {
        return HintStep {
            changed: false,
            timer: TimerEffect::Keep,
        };
    }
    win.last_focus = current_focus.clone();
    let focused_item = current_focus.as_ref().and_then(|(handle, origin)| {
        let item = win
            .controls
            .values()
            .find(|item| item.focus.as_ref() == Some(handle))
            .cloned()?;
        Some((item, *origin))
    });
    match focused_item {
        Some((item, FocusOrigin::Keyboard)) => win.state.on_keyboard_focus(HintTarget {
            id: item.id,
            text: item.text,
            anchor: item.anchor,
        }),
        Some((item, FocusOrigin::Pointer)) => win.state.on_pointer_focus(&item.id),
        None => win.state.on_focus_cleared(),
    }
}

fn prune_unpainted_controls(window: &mut Window, cx: &mut App) {
    if cx.try_global::<ControlHintGlobal>().is_none() {
        return;
    }
    let key = window.window_handle();
    let step = {
        let Some(win) = cx.global_mut::<ControlHintGlobal>().windows.get_mut(&key) else {
            return;
        };
        let painted = &win.painted_ids;
        let before = win.controls.len();
        win.controls.retain(|id, _| painted.contains(id));
        if win.controls.len() == before {
            return;
        }
        let present: Vec<HintTarget> = win
            .controls
            .values()
            .map(|item| HintTarget {
                id: item.id.clone(),
                text: item.text.clone(),
                anchor: item.anchor,
            })
            .collect();
        win.state.reconcile_controls(&present)
    };
    apply_hint_step(step, window, cx);
}

fn build_hint_visual(text: String, cx: &App) -> AnyElement {
    let palette = palette_for(cx);
    // Plain div with no role and no mouse listener: screen reader reads once, pointer passes through.
    div()
        .debug_selector(|| CONTROL_HINT_SELECTOR.to_string())
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .rounded_sm()
        .bg(rgb(palette.panel))
        .border_1()
        .border_color(rgb(palette.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .whitespace_nowrap()
        .child(text)
        .into_any_element()
}

fn rect_from_bounds(bounds: Bounds<Pixels>) -> HintRect {
    HintRect {
        x: bounds.origin.x.as_f32(),
        y: bounds.origin.y.as_f32(),
        width: bounds.size.width.as_f32(),
        height: bounds.size.height.as_f32(),
    }
}

fn ensure_hint_global(cx: &mut App) {
    if cx.try_global::<ControlHintGlobal>().is_none() {
        cx.set_global(ControlHintGlobal::default());
    }
}

fn zero_absolute_layout(window: &mut Window, cx: &mut App) -> LayoutId {
    let style = gpui::Style {
        position: Position::Absolute,
        size: gpui::Size {
            width: px(0.0).into(),
            height: px(0.0).into(),
        },
        ..Default::default()
    };
    window.request_layout(style, [], cx)
}

struct HintFrameResetElement;

impl Element for HintFrameResetElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (zero_absolute_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        ensure_hint_global(cx);
        let key = window.window_handle();
        let root_view = window.current_view();
        let win = cx
            .global_mut::<ControlHintGlobal>()
            .windows
            .entry(key)
            .or_default();
        win.prepainted_views.clear();
        win.prepainted_views.insert(root_view);
        win.seen_in_prepaint.clear();
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        ensure_hint_global(cx);
        let key = window.window_handle();
        let win = cx
            .global_mut::<ControlHintGlobal>()
            .windows
            .entry(key)
            .or_default();
        win.painted_ids.clear();
        register_hint_window_listeners(window);
    }
}

fn register_hint_window_listeners(window: &mut Window) {
    window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            let pointer = HintPoint {
                x: event.position.x.as_f32(),
                y: event.position.y.as_f32(),
            };
            on_window_pointer_move(pointer, window, cx);
        }
    });
    window.on_mouse_event(|_: &MouseDownEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            apply_window_step(window, cx, ControlHintState::on_press);
        }
    });
    window.on_mouse_event(|_: &ScrollEvent, phase, window, cx| {
        if phase == DispatchPhase::Capture {
            apply_window_step(window, cx, ControlHintState::on_scroll);
        }
    });
}

struct ControlHintLayerElement;

impl Element for ControlHintLayerElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (zero_absolute_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (text, anchor) = reconcile_frame_hints(window, cx)?;
        let mut element = build_hint_visual(text, cx);
        let measured = element.layout_as_root(AvailableSpace::min_size(), window, cx);
        let viewport = window.viewport_size();
        let placed = place_hint_rect(
            anchor,
            HintSize {
                width: measured.width.as_f32(),
                height: measured.height.as_f32(),
            },
            HintSize {
                width: viewport.width.as_f32(),
                height: viewport.height.as_f32(),
            },
        );
        let offset = point(px(placed.x), px(placed.y));
        window.with_absolute_element_offset(offset, |window| {
            element.prepaint(window, cx);
        });
        Some(element)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        prepaint: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(element) = prepaint.as_mut() {
            element.paint(window, cx);
        }
        window.defer(cx, |window, cx| {
            prune_unpainted_controls(window, cx);
        });
    }
}
