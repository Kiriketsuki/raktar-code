//! Shared scroll bar drawing, drag input and key stepping of spec 08 B66 and B67.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, AppContext, Bounds, Context, DispatchPhase, Entity, EntityId, FocusHandle, KeyDownEvent,
    ListOffset, ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, Role, ScrollHandle, Subscription, UniformListScrollHandle, WeakEntity, Window,
    canvas, div, px, rgb,
};

use crate::composer_model::KeyModifiers;
use crate::scroll_bar_model::{self, ScrollBarDrag};
use crate::scroll_keys_model::{ScrollFocus, ScrollKeyStep, scroll_key_step};
use crate::shared_texts;
use crate::theme::{self, SCROLL_BAR_HIT_WIDTH, SCROLL_BAR_WIDTH};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollMetrics {
    pub part_height: f32,
    pub content_height: f32,
    pub offset: f32,
}

#[derive(Clone)]
pub enum ScrollSource {
    Handle(ScrollHandle),
    List(ListState),
    UniformList(UniformListScrollHandle),
}

fn metrics_from(part: f32, max: f32, offset: f32) -> ScrollMetrics {
    if !part.is_finite() || !max.is_finite() || !offset.is_finite() {
        return ScrollMetrics {
            part_height: 0.0,
            content_height: 0.0,
            offset: 0.0,
        };
    }
    let part = part.max(0.0);
    let max = max.max(0.0);
    ScrollMetrics {
        part_height: part,
        content_height: part + max,
        offset: offset.clamp(0.0, max),
    }
}

fn handle_metrics(handle: &ScrollHandle) -> ScrollMetrics {
    metrics_from(
        handle.bounds().size.height.as_f32(),
        handle.max_offset().y.as_f32(),
        -handle.offset().y.as_f32(),
    )
}

fn set_handle_offset(handle: &ScrollHandle, offset: f32) {
    let current = handle.offset();
    let y = if offset.is_finite() {
        -offset.max(0.0)
    } else {
        0.0
    };
    handle.set_offset(Point::new(current.x, px(y)));
}

impl ScrollSource {
    pub fn metrics(&self) -> ScrollMetrics {
        match self {
            Self::Handle(handle) => handle_metrics(handle),
            Self::List(list) => metrics_from(
                list.viewport_bounds().size.height.as_f32(),
                list.max_offset_for_scrollbar().y.as_f32(),
                -list.scroll_px_offset_for_scrollbar().y.as_f32(),
            ),
            Self::UniformList(handle) => handle_metrics(&handle.0.borrow().base_handle),
        }
    }

    fn set_offset(&self, offset: f32) {
        match self {
            Self::Handle(handle) => set_handle_offset(handle, offset),
            Self::List(list) => {
                let y = if offset.is_finite() {
                    -offset.max(0.0)
                } else {
                    0.0
                };
                list.set_offset_from_scrollbar(Point::new(px(0.0), px(y)));
            }
            Self::UniformList(handle) => {
                set_handle_offset(&handle.0.borrow().base_handle, offset);
            }
        }
    }

    fn drag_changed(&self, started: bool) {
        if let Self::List(list) = self {
            if started {
                list.scrollbar_drag_started();
            } else {
                list.scrollbar_drag_ended();
            }
        }
    }

    fn apply_step(&self, step: ScrollKeyStep) {
        if let Self::List(list) = self {
            match step {
                ScrollKeyStep::Move(delta) => list.scroll_by(px(delta)),
                ScrollKeyStep::Start => list.scroll_to(ListOffset {
                    item_ix: 0,
                    offset_in_item: px(0.0),
                }),
                ScrollKeyStep::End => list.scroll_to_end(),
            }
            return;
        }
        let metrics = self.metrics();
        let max = (metrics.content_height - metrics.part_height).max(0.0);
        let target = match step {
            ScrollKeyStep::Move(delta) => (metrics.offset + delta).clamp(0.0, max),
            ScrollKeyStep::Start => 0.0,
            ScrollKeyStep::End => max,
        };
        self.set_offset(target);
    }
}

pub type ScrollBarCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Default)]
struct ScrollKeyOwners {
    entries: RefCell<Vec<(FocusHandle, ScrollFocus)>>,
}

impl gpui::Global for ScrollKeyOwners {}

pub fn register_scroll_key_owner(handle: FocusHandle, kind: ScrollFocus, cx: &mut App) {
    if cx.try_global::<ScrollKeyOwners>().is_none() {
        cx.set_global(ScrollKeyOwners::default());
    }
    if let Some(owners) = cx.try_global::<ScrollKeyOwners>() {
        owners.entries.borrow_mut().push((handle, kind));
    }
}

pub fn scroll_focus(window: &Window, cx: &App) -> ScrollFocus {
    let Some(focused) = window.focused(cx) else {
        return ScrollFocus::Part;
    };
    cx.try_global::<ScrollKeyOwners>()
        .and_then(|owners| {
            owners
                .entries
                .borrow()
                .iter()
                .find(|(handle, _)| *handle == focused)
                .map(|(_, kind)| *kind)
        })
        .unwrap_or(ScrollFocus::Part)
}

pub fn handle_scroll_key(
    source: &ScrollSource,
    bar: &Entity<ScrollBarView>,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let metrics = source.metrics();
    if metrics.content_height <= metrics.part_height {
        return false;
    }
    let focus = scroll_focus(window, cx);
    let modifiers = KeyModifiers {
        shift: event.keystroke.modifiers.shift,
        alt: event.keystroke.modifiers.alt,
        control: event.keystroke.modifiers.control,
        platform: event.keystroke.modifiers.platform,
        function: event.keystroke.modifiers.function,
    };
    let Some(step) = scroll_key_step(
        event.keystroke.key.as_str(),
        metrics.part_height,
        focus,
        modifiers,
    ) else {
        return false;
    };
    source.apply_step(step);
    bar.update(cx, |bar, cx| bar.notify_change(window, cx));
    true
}

pub struct ScrollBarView {
    source: ScrollSource,
    id: String,
    on_change: Option<ScrollBarCallback>,
    drag: Option<ScrollBarDrag>,
    bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
    _activation: Option<Subscription>,
}

impl ScrollBarView {
    pub fn new(
        source: ScrollSource,
        id: impl Into<String>,
        on_change: Option<ScrollBarCallback>,
    ) -> Self {
        Self {
            source,
            id: id.into(),
            on_change,
            drag: None,
            bounds: Rc::new(RefCell::new(None)),
            _activation: None,
        }
    }

    pub fn for_owner(source: ScrollSource, id: impl Into<String>, owner: EntityId) -> Self {
        let on_change: ScrollBarCallback = Rc::new(move |_, cx| cx.notify(owner));
        Self::new(source, id, Some(on_change))
    }

    pub fn spawn(
        source: ScrollSource,
        id: impl Into<String>,
        owner: EntityId,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|_| Self::for_owner(source, id, owner))
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if self.end_drag_state() {
            cx.notify();
        }
    }

    pub fn notify_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(callback) = self.on_change.clone() {
            let app: &mut App = cx;
            callback(window, app);
        }
        cx.notify();
    }

    fn end_drag_state(&mut self) -> bool {
        if self.drag.take().is_some() {
            self.source.drag_changed(false);
            true
        } else {
            false
        }
    }

    fn ensure_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self._activation.is_none() {
            self._activation = Some(cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.end_drag_state() {
                    this.notify_change(window, cx);
                }
            }));
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(bounds) = *self.bounds.borrow() else {
            return;
        };
        let (part, content, offset) = {
            let metrics = self.source.metrics();
            (metrics.part_height, metrics.content_height, metrics.offset)
        };
        let y = event.position.y.as_f32() - bounds.top().as_f32();
        let Some(thumb) = scroll_bar_model::thumb(part, content, offset) else {
            return;
        };
        let (drag, offset) = if thumb.contains(y) {
            (
                scroll_bar_model::ScrollBarDrag::grab(part, content, offset, y),
                None,
            )
        } else {
            let press = scroll_bar_model::offset_for_track_press(part, content, y);
            let drag = press.and_then(|offset| {
                scroll_bar_model::ScrollBarDrag::after_track_press(part, content, offset, y)
            });
            (drag, press)
        };
        let Some(drag) = drag else { return };
        self.source.drag_changed(true);
        if let Some(offset) = offset {
            self.source.set_offset(offset);
        }
        self.drag = Some(drag);
        cx.stop_propagation();
        self.notify_change(window, cx);
    }

    fn on_pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(drag) = self.drag else { return false };
        if !event.dragging() {
            if self.end_drag_state() {
                self.notify_change(window, cx);
            }
            return true;
        }
        let Some(bounds) = *self.bounds.borrow() else {
            return true;
        };
        let y = event.position.y.as_f32() - bounds.top().as_f32();
        self.source.set_offset(drag.offset_for_pointer(y));
        self.notify_change(window, cx);
        true
    }

    fn on_pointer_up(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.end_drag_state() {
            self.notify_change(window, cx);
            true
        } else {
            false
        }
    }
}

impl Drop for ScrollBarView {
    fn drop(&mut self) {
        self.end_drag_state();
    }
}

fn register_drag_listeners(window: &mut Window, weak: WeakEntity<ScrollBarView>) {
    let weak_move = weak.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let handled = weak_move
            .update(cx, |bar, cx| bar.on_pointer_move(event, window, cx))
            .unwrap_or(false);
        if handled {
            cx.stop_propagation();
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
            return;
        }
        let handled = weak
            .update(cx, |bar, cx| bar.on_pointer_up(window, cx))
            .unwrap_or(false);
        if handled {
            cx.stop_propagation();
        }
    });
}

impl Render for ScrollBarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_activation(window, cx);
        let metrics = self.source.metrics();
        if self.drag.is_some() && metrics.content_height <= metrics.part_height {
            self.end_drag_state();
        }
        let thumb = match self.drag {
            Some(drag) => Some(drag.thumb_at(metrics.offset)),
            None => {
                scroll_bar_model::thumb(metrics.part_height, metrics.content_height, metrics.offset)
            }
        };
        self.bar_element(thumb, metrics, cx)
    }
}

impl ScrollBarView {
    fn bar_element(
        &self,
        thumb: Option<scroll_bar_model::ScrollThumb>,
        rendered: ScrollMetrics,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let capture = self.capture_element(rendered, cx);
        match thumb {
            Some(thumb) => self.hit_element(thumb, capture, cx),
            None => div()
                .absolute()
                .size(px(0.0))
                .child(capture)
                .into_any_element(),
        }
    }

    fn capture_element(&self, rendered: ScrollMetrics, cx: &mut Context<Self>) -> gpui::AnyElement {
        let bounds_cell = self.bounds.clone();
        let weak = cx.weak_entity();
        let source = self.source.clone();
        let owner = self.on_change.clone();
        let bar_id = cx.entity_id();
        canvas(
            move |bounds, window, _cx| {
                *bounds_cell.borrow_mut() = Some(bounds);
                if source.metrics() != rendered {
                    window.on_next_frame(move |window, cx| {
                        cx.notify(bar_id);
                        if let Some(callback) = owner {
                            callback(window, cx);
                        }
                    });
                }
            },
            move |_, _, window, _| register_drag_listeners(window, weak.clone()),
        )
        .absolute()
        .size_full()
        .into_any_element()
    }

    fn hit_element(
        &self,
        thumb: scroll_bar_model::ScrollThumb,
        capture: gpui::AnyElement,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = theme::palette_for(cx);
        let hit_id = format!("{}-hit", self.id);
        let hit_debug = self.id.clone();
        let thumb_id = format!("{}-thumb", self.id);
        let thumb_debug = thumb_id.clone();
        div()
            .id(hit_id)
            .debug_selector(move || hit_debug.clone())
            .role(Role::ScrollBar)
            .aria_label(shared_texts::SCROLL_BAR_LABEL)
            .occlude()
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .w(px(SCROLL_BAR_HIT_WIDTH))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .child(capture)
            .child(
                div()
                    .id(thumb_id)
                    .debug_selector(move || thumb_debug.clone())
                    .absolute()
                    .right_0()
                    .top(px(thumb.top))
                    .w(px(SCROLL_BAR_WIDTH))
                    .h(px(thumb.height))
                    .bg(rgb(palette.scroll_thumb)),
            )
            .into_any_element()
    }
}
