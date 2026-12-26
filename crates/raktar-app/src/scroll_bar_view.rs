//! Shared scroll bar drawing, drag input and key stepping of spec 08 B66 and B67.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, AppContext, Bounds, Context, DispatchPhase, Entity, EntityId, KeyDownEvent, ListOffset,
    ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    Role, ScrollHandle, Subscription, UniformListScrollHandle, WeakEntity, Window, canvas, div, px,
    rgb,
};

use crate::composer_model::KeyModifiers;
use crate::scroll_bar_model::{self, ScrollBarDrag};
use crate::scroll_keys_model::{
    ScrollFocus, ScrollHoldState, ScrollKeyStep, part_scroll_key_step, scale_scroll_step,
    scroll_key_step,
};
use crate::shared_texts;
use crate::theme::{self, SCROLL_BAR_HIT_WIDTH, SCROLL_BAR_WIDTH, SCROLL_THUMB_MIN_HEIGHT};

const DRAG_PART_HEIGHT_EPSILON: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollMetrics {
    pub part_height: f32,
    pub content_height: f32,
    pub offset: f32,
}

pub trait ScrollTarget {
    fn metrics(&self) -> ScrollMetrics;
    fn start_thumb_grab(
        &self,
        pointer_y: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<scroll_bar_model::ScrollThumb>;
    fn start_track_press(
        &self,
        pointer_y: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<scroll_bar_model::ScrollThumb>;
    fn drag_move(
        &self,
        pointer_y: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<scroll_bar_model::ScrollThumb>;
    fn drag_thumb(&self) -> Option<scroll_bar_model::ScrollThumb>;
    fn drag_part_height(&self) -> Option<f32>;
    fn end_drag(&self, window: Option<&mut Window>, cx: Option<&mut App>);
    fn is_dragging(&self) -> bool;
}

#[derive(Clone)]
pub enum ScrollSource {
    Handle(ScrollHandle),
    List(ListState),
    UniformList(UniformListScrollHandle),
    Custom(Rc<dyn ScrollTarget>),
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
            Self::Custom(target) => target.metrics(),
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
            Self::Custom(_) => {}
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

pub(crate) const SINGLE_LINE_TEXT_FIELD_KEY_CONTEXT: &str = "SingleLineTextField";
pub(crate) const MULTI_LINE_TEXT_FIELD_KEY_CONTEXT: &str = "MultiLineTextField";
pub(crate) const OPEN_LIST_KEY_CONTEXT: &str = "ListPanel";

pub fn scroll_focus(window: &Window, _cx: &App) -> ScrollFocus {
    for context in window.context_stack().into_iter().rev() {
        if context.contains(OPEN_LIST_KEY_CONTEXT) {
            return ScrollFocus::OpenList;
        }
        if context.contains(MULTI_LINE_TEXT_FIELD_KEY_CONTEXT) {
            return ScrollFocus::MultiLineTextField;
        }
        if context.contains(SINGLE_LINE_TEXT_FIELD_KEY_CONTEXT) {
            return ScrollFocus::SingleLineTextField;
        }
    }
    ScrollFocus::Part
}

fn event_modifiers(event: &KeyDownEvent) -> KeyModifiers {
    KeyModifiers {
        shift: event.keystroke.modifiers.shift,
        alt: event.keystroke.modifiers.alt,
        control: event.keystroke.modifiers.control,
        platform: event.keystroke.modifiers.platform,
        function: event.keystroke.modifiers.function,
    }
}

pub fn apply_scroll_key_step(source: &ScrollSource, step: ScrollKeyStep) {
    source.apply_step(step);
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
    let modifiers = event_modifiers(event);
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

pub fn handle_part_scroll_key(
    source: &ScrollSource,
    bar: &Entity<ScrollBarView>,
    hold: &mut ScrollHoldState,
    now_ms: u64,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let metrics = source.metrics();
    if metrics.content_height <= metrics.part_height {
        hold.reset();
        return false;
    }
    let focus = scroll_focus(window, cx);
    let modifiers = event_modifiers(event);
    let key = event.keystroke.key.as_str();
    let Some(step) = part_scroll_key_step(key, metrics.part_height, focus, modifiers) else {
        hold.reset();
        return false;
    };
    let is_held = crate::x11_held_key::is_key_held(event, window, cx);
    let multiplier = hold.multiplier(key, is_held, now_ms);
    apply_scroll_key_step(source, scale_scroll_step(step, multiplier));
    bar.update(cx, |bar, cx| bar.notify_change(window, cx));
    true
}

pub struct ScrollBarView {
    source: ScrollSource,
    id: String,
    on_change: Option<ScrollBarCallback>,
    on_drag_start: Option<ScrollBarCallback>,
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
            on_drag_start: None,
            drag: None,
            bounds: Rc::new(RefCell::new(None)),
            _activation: None,
        }
    }

    pub fn set_on_drag_start(&mut self, callback: ScrollBarCallback) {
        self.on_drag_start = Some(callback);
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
        match &self.source {
            ScrollSource::Custom(target) => target.is_dragging(),
            _ => self.drag.is_some(),
        }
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
        if let ScrollSource::Custom(target) = &self.source {
            if target.is_dragging() {
                target.end_drag(None, None);
                return true;
            }
            return false;
        }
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
        // Left clicks on the bar hit strip never fall through to content behind it.
        cx.stop_propagation();
        let Some(bounds) = *self.bounds.borrow() else {
            return;
        };
        let metrics = self.source.metrics();
        let y = event.position.y.as_f32() - bounds.top().as_f32();
        let Some(thumb) =
            scroll_bar_model::thumb(metrics.part_height, metrics.content_height, metrics.offset)
        else {
            return;
        };
        if let ScrollSource::Custom(target) = self.source.clone() {
            self.start_custom_drag(&target, thumb, y, window, cx);
            return;
        }
        self.start_model_drag(metrics, thumb, y, window, cx);
    }

    fn notify_drag_start(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(callback) = self.on_drag_start.clone() {
            let app: &mut App = cx;
            callback(window, app);
        }
    }

    fn start_custom_drag(
        &mut self,
        target: &Rc<dyn ScrollTarget>,
        thumb: scroll_bar_model::ScrollThumb,
        y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app: &mut App = cx;
        let started = if thumb.contains(y) {
            target.start_thumb_grab(y, window, app)
        } else {
            target.start_track_press(y, window, app)
        };
        if started.is_some() {
            cx.stop_propagation();
            self.notify_drag_start(window, cx);
            self.notify_change(window, cx);
        }
    }

    fn start_model_drag(
        &mut self,
        metrics: ScrollMetrics,
        thumb: scroll_bar_model::ScrollThumb,
        y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (part, content, offset) = (metrics.part_height, metrics.content_height, metrics.offset);
        let (drag, next_offset) = if thumb.contains(y) {
            (
                scroll_bar_model::ScrollBarDrag::grab(part, content, offset, y),
                None,
            )
        } else {
            let press = scroll_bar_model::offset_for_track_press(part, content, y);
            let drag = press.and_then(|value| {
                scroll_bar_model::ScrollBarDrag::after_track_press(part, content, value, y)
            });
            (drag, press)
        };
        let Some(drag) = drag else { return };
        self.source.drag_changed(true);
        if let Some(value) = next_offset {
            self.source.set_offset(value);
        }
        self.drag = Some(drag);
        cx.stop_propagation();
        self.notify_drag_start(window, cx);
        self.notify_change(window, cx);
    }

    fn on_pointer_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let ScrollSource::Custom(target) = self.source.clone() {
            return self.on_custom_pointer_move(&target, event, window, cx);
        }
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

    fn on_custom_pointer_move(
        &mut self,
        target: &Rc<dyn ScrollTarget>,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !target.is_dragging() {
            return false;
        }
        if !event.dragging() {
            let app: &mut App = cx;
            target.end_drag(Some(window), Some(app));
            self.notify_change(window, cx);
            return true;
        }
        let Some(bounds) = *self.bounds.borrow() else {
            return true;
        };
        let y = event.position.y.as_f32() - bounds.top().as_f32();
        let app: &mut App = cx;
        if target.drag_move(y, window, app).is_some() {
            self.notify_change(window, cx);
        }
        true
    }

    fn on_pointer_up(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let ScrollSource::Custom(target) = self.source.clone() {
            if target.is_dragging() {
                let app: &mut App = cx;
                target.end_drag(Some(window), Some(app));
                self.notify_change(window, cx);
                return true;
            }
            return false;
        }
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
        let too_short = metrics.content_height <= metrics.part_height
            || metrics.part_height < SCROLL_THUMB_MIN_HEIGHT;
        let thumb = match self.source.clone() {
            ScrollSource::Custom(target) if target.is_dragging() => {
                let resized = target.drag_part_height().is_some_and(|start| {
                    (start - metrics.part_height).abs() > DRAG_PART_HEIGHT_EPSILON
                });
                if too_short || resized {
                    target.end_drag(None, None);
                    scroll_bar_model::thumb(
                        metrics.part_height,
                        metrics.content_height,
                        metrics.offset,
                    )
                } else {
                    target.drag_thumb()
                }
            }
            _ => {
                let resized = self.drag.is_some_and(|drag| {
                    (drag.part_height() - metrics.part_height).abs() > DRAG_PART_HEIGHT_EPSILON
                });
                if self.drag.is_some() && (too_short || resized) {
                    self.end_drag_state();
                }
                match self.drag {
                    Some(drag) => Some(drag.thumb_at(metrics.offset)),
                    None => scroll_bar_model::thumb(
                        metrics.part_height,
                        metrics.content_height,
                        metrics.offset,
                    ),
                }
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
                let current = source.metrics();
                // Keep the thumb locked to the drag model during custom drags.
                let needs_redraw = match &source {
                    ScrollSource::Custom(target) if target.is_dragging() => {
                        current.part_height != rendered.part_height
                    }
                    _ => current != rendered,
                };
                if needs_redraw {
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
            .block_mouse_except_scroll()
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .w(px(SCROLL_BAR_HIT_WIDTH))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_any_mouse_down(|event, _window, cx| {
                if event.button != MouseButton::Left {
                    cx.stop_propagation();
                }
            })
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
