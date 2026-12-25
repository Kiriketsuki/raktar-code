use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::notice_copy::{
    NoticeCopyControlProps, SelectableNoticeTextActions, SelectableNoticeTextProps,
    render_notice_copy_control, render_selectable_notice_text, write_clipboard_verified,
};
use crate::notice_copy_rule::{
    COPY_REASON_ARIA_LABEL, NOTICE_COPIED_DURATION, NoticeCopyFeedback, NoticeTextSelection,
};
use crate::notices::{Notice, NoticeActionButton, NoticeKind, NoticeList, NoticePause};
use crate::settings_reset_model::notice_box_bounds;
use crate::shared_texts::{CLOSE_NOTICE_LABEL, CLOSE_NOTICE_TEXT};
pub use crate::standing_notice_view::StandingNoticeView;
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, BackgroundExecutor, ClickEvent, ClipboardItem, Context, Div, EventEmitter,
    FocusHandle, HoverListenerMode, MouseButton, Role, Stateful, Subscription, Window, div, px,
    rgb,
};
use std::rc::Rc;
use std::time::Duration;

type ElapsedClock = Box<dyn Fn(&BackgroundExecutor) -> Duration>;

const NOTICE_TEXT_SHRINK: f32 = 1.0;

struct NoticeItem {
    id: String,
    close_focus: FocusHandle,
    copy_focus: Option<FocusHandle>,
    reason_copy_focus: Option<FocusHandle>,
    action_focus: Option<FocusHandle>,
    text_focus: FocusHandle,
    _focus_in: Subscription,
    _focus_out: Subscription,
    _text_focus_in: Subscription,
    _text_focus_out: Subscription,
    _copy_focus_in: Option<Subscription>,
    _copy_focus_out: Option<Subscription>,
    _reason_copy_focus_in: Option<Subscription>,
    _reason_copy_focus_out: Option<Subscription>,
    _action_focus_in: Option<Subscription>,
    _action_focus_out: Option<Subscription>,
}

impl NoticeItem {
    fn has_focus(&self, window: &Window) -> bool {
        self.close_focus.is_focused(window)
            || self.text_focus.is_focused(window)
            || self
                .copy_focus
                .as_ref()
                .is_some_and(|handle| handle.is_focused(window))
            || self
                .reason_copy_focus
                .as_ref()
                .is_some_and(|handle| handle.is_focused(window))
            || self
                .action_focus
                .as_ref()
                .is_some_and(|handle| handle.is_focused(window))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeDismissed {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeActionActivated {
    pub notice_id: String,
    pub action_id: String,
}

impl EventEmitter<NoticeDismissed> for NoticeHost {}
impl EventEmitter<NoticeActionActivated> for NoticeHost {}

pub struct NoticeHost {
    list: NoticeList,
    items: Vec<NoticeItem>,
    pause: NoticePause,
    copy_feedback: NoticeCopyFeedback,
    selection: NoticeTextSelection,
    timer_generation: u64,
    clock: ElapsedClock,
    _activation: Subscription,
}

#[derive(Clone, Copy)]
struct NoticeRenderCtx {
    palette: Palette,
    origin: FocusOrigin,
    max_height: f32,
}

impl NoticeHost {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let start = cx.background_executor().now();
        let clock: ElapsedClock =
            Box::new(move |e: &BackgroundExecutor| e.now().duration_since(start));
        let mut pause = NoticePause::active();
        pause.window_active = window.is_window_active();
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            this.on_activation(window, cx);
        });
        Self {
            list: NoticeList::new(),
            items: Vec::new(),
            pause,
            copy_feedback: NoticeCopyFeedback::new(),
            selection: NoticeTextSelection::new(),
            timer_generation: 0,
            clock,
            _activation: activation,
        }
    }

    pub fn notices(&self) -> &[Notice] {
        self.list.notices()
    }

    pub fn has_text_focus(&self, window: &Window) -> bool {
        self.items
            .iter()
            .any(|item| item.text_focus.is_focused(window))
    }

    pub fn tab_stops(&self) -> Vec<FocusHandle> {
        let mut stops = Vec::new();
        for item in &self.items {
            if let Some(action) = &item.action_focus {
                stops.push(action.clone());
            }
            if let Some(copy) = &item.copy_focus {
                stops.push(copy.clone());
            }
            if let Some(reason_copy) = &item.reason_copy_focus {
                stops.push(reason_copy.clone());
            }
            stops.push(item.close_focus.clone());
        }
        stops
    }

    pub fn push(&mut self, notice: Notice, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let pause = self.pause.clone();
        self.copy_feedback.clear_if_id(&notice.id);
        self.selection.clear_if_id(&notice.id);
        self.list = self.list.clone().push(notice, now, &pause);
        let newest = self.list.notices().first().cloned();
        self.prune_items();
        if let Some(notice) = newest {
            self.ensure_item(&notice, window, cx);
        }
        self.schedule_timer(cx);
        cx.notify();
    }

    pub fn dismiss(&mut self, id: &str, cx: &mut Context<Self>) {
        self.copy_feedback.clear_if_id(id);
        self.selection.clear_if_id(id);
        self.list = self.list.clone().remove(id);
        self.prune_items();
        self.schedule_timer(cx);
        cx.emit(NoticeDismissed { id: id.to_string() });
        cx.notify();
    }

    pub fn remove(&mut self, id: &str, cx: &mut Context<Self>) {
        self.copy_feedback.clear_if_id(id);
        self.selection.clear_if_id(id);
        self.list = self.list.clone().remove(id);
        self.prune_items();
        self.schedule_timer(cx);
        cx.notify();
    }

    fn now(&self, cx: &App) -> Duration {
        (self.clock)(cx.background_executor())
    }

    fn advance_to_now(&mut self, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let pause = self.pause.clone();
        self.list = self.list.clone().advance(now, &pause);
        self.prune_items();
    }

    fn on_activation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.advance_to_now(cx);
        self.pause.window_active = window.is_window_active();
        self.schedule_timer(cx);
        cx.notify();
    }

    fn item_has_focus(&self, id: &str, window: &Window) -> bool {
        self.items
            .iter()
            .find(|item| item.id == id)
            .is_some_and(|item| item.has_focus(window))
    }

    fn set_pause(&mut self, id: String, active: bool, focus: bool, cx: &mut Context<Self>) {
        self.advance_to_now(cx);
        let slot = if focus {
            &mut self.pause.focus_on
        } else {
            &mut self.pause.pointer_on
        };
        if active {
            *slot = Some(id);
        } else if slot.as_deref() == Some(id.as_str()) {
            *slot = None;
        }
        self.schedule_timer(cx);
        cx.notify();
    }

    fn copy_reason(&mut self, id: &str, reason: String, cx: &mut Context<Self>) {
        if !write_clipboard_verified(reason, cx) {
            return;
        }
        let generation = self.copy_feedback.mark_copied(id);
        self.schedule_copy_timer(generation, cx);
        cx.notify();
    }

    fn schedule_copy_timer(&self, generation: u64, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_COPIED_DURATION).await;
            let updated = this.update(cx, |this, cx| {
                if this.copy_feedback.expire_generation(generation) {
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The view is gone, so the timer stops.
            }
        })
        .detach();
    }

    fn schedule_timer(&mut self, cx: &mut Context<Self>) {
        self.timer_generation = self.timer_generation.wrapping_add(1);
        let Some(delay) = self.list.next_expiry(&self.pause) else {
            return;
        };
        let generation = self.timer_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let updated = this.update(cx, |this, cx| {
                if this.timer_generation == generation {
                    this.advance_to_now(cx);
                    this.schedule_timer(cx);
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The view is gone, so the timer stops.
            }
        })
        .detach();
    }

    fn prune_items(&mut self) {
        let ids: Vec<String> = self
            .list
            .notices()
            .iter()
            .map(|notice| notice.id.clone())
            .collect();
        self.items
            .retain(|item| ids.iter().any(|id| id == &item.id));
        self.selection.clear_unless_in(&ids);
        for slot in [&mut self.pause.pointer_on, &mut self.pause.focus_on] {
            if slot.as_ref().is_some_and(|id| !ids.contains(id)) {
                *slot = None;
            }
        }
    }

    fn focus_pause_pair(
        handle: &FocusHandle,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Subscription, Subscription) {
        let enter_id = id.to_string();
        let focus_in = cx.on_focus_in(handle, window, move |this, _window, cx| {
            this.set_pause(enter_id.clone(), true, true, cx);
        });
        let leave_id = id.to_string();
        let focus_out = cx.on_blur(handle, window, move |this, window, cx| {
            if !this.item_has_focus(&leave_id, window) {
                this.set_pause(leave_id.clone(), false, true, cx);
            }
        });
        (focus_in, focus_out)
    }

    fn ensure_optional_button_focus(
        needed: bool,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Option<FocusHandle>,
        Option<Subscription>,
        Option<Subscription>,
    ) {
        if !needed {
            return (None, None, None);
        }
        let handle = control_focus_handle(cx);
        let (focus_in, focus_out) = Self::focus_pause_pair(&handle, id, window, cx);
        (Some(handle), Some(focus_in), Some(focus_out))
    }

    #[allow(clippy::too_many_arguments)]
    fn update_item_buttons(
        item: &mut NoticeItem,
        id: &str,
        needs_copy: bool,
        needs_reason_copy: bool,
        needs_action: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if item.copy_focus.is_some() != needs_copy {
            let (focus, focus_in, focus_out) =
                Self::ensure_optional_button_focus(needs_copy, id, window, cx);
            item.copy_focus = focus;
            item._copy_focus_in = focus_in;
            item._copy_focus_out = focus_out;
        }
        if item.reason_copy_focus.is_some() != needs_reason_copy {
            let (focus, focus_in, focus_out) =
                Self::ensure_optional_button_focus(needs_reason_copy, id, window, cx);
            item.reason_copy_focus = focus;
            item._reason_copy_focus_in = focus_in;
            item._reason_copy_focus_out = focus_out;
        }
        if item.action_focus.is_some() != needs_action {
            let (focus, focus_in, focus_out) =
                Self::ensure_optional_button_focus(needs_action, id, window, cx);
            item.action_focus = focus;
            item._action_focus_in = focus_in;
            item._action_focus_out = focus_out;
        }
    }

    fn build_new_item(
        notice: &Notice,
        needs_copy: bool,
        needs_reason_copy: bool,
        needs_action: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NoticeItem {
        let close_focus = control_focus_handle(cx);
        let (focus_in, focus_out) = Self::focus_pause_pair(&close_focus, &notice.id, window, cx);
        // Plain focus handle so selectable text does not add a Tab stop.
        let text_focus = cx.focus_handle();
        let (text_focus_in, text_focus_out) =
            Self::focus_pause_pair(&text_focus, &notice.id, window, cx);
        let (copy_focus, copy_focus_in, copy_focus_out) =
            Self::ensure_optional_button_focus(needs_copy, &notice.id, window, cx);
        let (reason_copy_focus, reason_copy_focus_in, reason_copy_focus_out) =
            Self::ensure_optional_button_focus(needs_reason_copy, &notice.id, window, cx);
        let (action_focus, action_focus_in, action_focus_out) =
            Self::ensure_optional_button_focus(needs_action, &notice.id, window, cx);
        NoticeItem {
            id: notice.id.clone(),
            close_focus,
            copy_focus,
            reason_copy_focus,
            action_focus,
            text_focus,
            _focus_in: focus_in,
            _focus_out: focus_out,
            _text_focus_in: text_focus_in,
            _text_focus_out: text_focus_out,
            _copy_focus_in: copy_focus_in,
            _copy_focus_out: copy_focus_out,
            _reason_copy_focus_in: reason_copy_focus_in,
            _reason_copy_focus_out: reason_copy_focus_out,
            _action_focus_in: action_focus_in,
            _action_focus_out: action_focus_out,
        }
    }

    fn ensure_item(&mut self, notice: &Notice, window: &mut Window, cx: &mut Context<Self>) {
        let needs_copy = notice.copy_text.is_some();
        let needs_reason_copy = notice.copy_reason().is_some();
        let needs_action = notice.action.is_some();
        if let Some(index) = self.items.iter().position(|item| item.id == notice.id) {
            let mut item = self.items.remove(index);
            Self::update_item_buttons(
                &mut item,
                &notice.id,
                needs_copy,
                needs_reason_copy,
                needs_action,
                window,
                cx,
            );
            let still_focused = item.has_focus(window);
            self.items.insert(0, item);
            if self.pause.focus_on.as_deref() == Some(notice.id.as_str()) && !still_focused {
                self.pause.focus_on = None;
            }
            return;
        }
        let item = Self::build_new_item(
            notice,
            needs_copy,
            needs_reason_copy,
            needs_action,
            window,
            cx,
        );
        self.items.insert(0, item);
    }

    fn text_actions(
        &self,
        id: String,
        text: String,
        cx: &Context<Self>,
    ) -> SelectableNoticeTextActions {
        let (wb, bid, bt) = (cx.weak_entity(), id.clone(), text.clone());
        let (we, eid, et) = (cx.weak_entity(), id.clone(), text.clone());
        let (wf, wc) = (cx.weak_entity(), cx.weak_entity());
        SelectableNoticeTextActions {
            on_begin: Rc::new(move |offset, _window, cx| {
                let _ = wb.update(cx, |this, cx| {
                    this.selection.begin(&bid, offset, &bt);
                    cx.notify();
                });
            }),
            on_extend: Rc::new(move |offset, _window, cx| {
                let _ = we.update(cx, |this, cx| {
                    if this.selection.extend(&eid, offset, &et) {
                        cx.notify();
                    }
                });
            }),
            on_finish: Rc::new(move |_window, cx| {
                let _ = wf.update(cx, |this, _cx| this.selection.finish());
            }),
            on_copy: Rc::new(move |_window, cx| {
                let _ = wc.update(cx, |this, cx| {
                    if let Some(selected) = this.selection.selected_text(&id, &text) {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                        cx.stop_propagation();
                    }
                });
            }),
        }
    }

    fn render_action(
        index: usize,
        notice_id: &str,
        action: &NoticeActionButton,
        focus: &FocusHandle,
        ctx: NoticeRenderCtx,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let emit_notice_id = notice_id.to_string();
        let emit_action_id = action.id.clone();
        let label = action.label.clone();
        let element = div()
            .id(format!("notice-action-{notice_id}"))
            .flex_none()
            .role(Role::Button)
            .aria_label(label.clone())
            .debug_selector(move || format!("notice-action-{index}"))
            .px(px(theme::CONTROL_PADDING_X))
            .py(px(theme::CONTROL_PADDING_Y))
            .border_1()
            .border_color(rgb(ctx.palette.border))
            .rounded_sm()
            .text_color(rgb(ctx.palette.foreground))
            .on_click(cx.listener(move |_this, _: &ClickEvent, _window, cx| {
                cx.emit(NoticeActionActivated {
                    notice_id: emit_notice_id.clone(),
                    action_id: emit_action_id.clone(),
                });
            }))
            .child(label);
        apply_control_look(
            element,
            Some(focus),
            ControlLook::button(ctx.palette, ctx.origin, true),
        )
    }

    fn render_close(
        index: usize,
        item: &NoticeItem,
        palette: Palette,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = item.id.clone();
        let element = div()
            .id(format!("notice-close-{}", item.id))
            .flex_none()
            .role(Role::Button)
            .aria_label(CLOSE_NOTICE_LABEL)
            .debug_selector(move || format!("notice-close-{index}"))
            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.dismiss(&id, cx);
            }))
            .child(CLOSE_NOTICE_TEXT);
        apply_control_look(
            element,
            Some(&item.close_focus),
            ControlLook::borderless_button(palette, origin, true),
        )
    }

    fn render_copy_slot(
        &self,
        index: usize,
        notice: &Notice,
        item: &NoticeItem,
        ctx: NoticeRenderCtx,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if let (Some(copy_text), Some(copy_focus)) =
            (notice.copy_text.clone(), item.copy_focus.as_ref())
        {
            return Some(render_message_copy(
                index,
                &notice.id,
                copy_text,
                copy_focus,
                ctx.palette,
                ctx.origin,
                cx,
            ));
        }
        let reason = notice.copy_reason().map(str::to_string)?;
        let reason_focus = item.reason_copy_focus.as_ref()?;
        let reason_id = notice.id.clone();
        let props = NoticeCopyControlProps {
            id: format!("notice-reason-copy-{}", notice.id),
            debug_id: format!("notice-reason-copy-{index}"),
            aria_label: COPY_REASON_ARIA_LABEL,
            copied: self.copy_feedback.is_copied(&notice.id),
            focus: reason_focus,
            palette: ctx.palette,
            origin: ctx.origin,
            bordered: false,
        };
        Some(render_notice_copy_control(
            props,
            cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.copy_reason(&reason_id, reason.clone(), cx);
            }),
        ))
    }

    fn render_notice_box(
        index: usize,
        notice: &Notice,
        ctx: NoticeRenderCtx,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = notice.id.clone();
        div()
            .id(format!("notice-row-{}", notice.id))
            .occlude()
            .role(notice_role(notice.kind))
            .aria_label(notice.text.clone())
            .debug_selector(move || format!("notice-item-{index}"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                this.set_pause(id.clone(), *hovered, false, cx);
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .gap(px(theme::CONTENT_GAP))
            .bg(rgb(ctx.palette.panel))
            .border_1()
            .border_color(rgb(ctx.palette.border))
            .rounded_sm()
            .px(px(theme::CONTROL_PADDING_X))
            .py(px(theme::CONTROL_PADDING_Y))
            .text_color(rgb(ctx.palette.foreground))
    }

    fn render_notice(
        &self,
        index: usize,
        notice: &Notice,
        item: &NoticeItem,
        ctx: NoticeRenderCtx,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let text_el = render_selectable_notice_text(
            SelectableNoticeTextProps {
                id: format!("notice-text-{}", notice.id),
                debug_id: format!("notice-text-{index}"),
                text: notice.text.clone(),
                selection: self.selection.selected_range(&notice.id, &notice.text),
                palette: ctx.palette,
                focus: &item.text_focus,
                single_line: false,
            },
            self.text_actions(notice.id.clone(), notice.text.clone(), cx),
        );
        let box_view = Self::render_notice_box(index, notice, ctx, cx);
        if let (Some(action), Some(action_focus)) =
            (notice.action.as_ref(), item.action_focus.as_ref())
        {
            return Self::render_action_notice(
                box_view,
                text_el,
                index,
                notice,
                item,
                action,
                action_focus,
                ctx,
                cx,
            );
        }
        let mut row = box_view
            .flex()
            .justify_between()
            .items_center()
            .child(text_el);
        if let Some(copy) = self.render_copy_slot(index, notice, item, ctx, cx) {
            row = row.child(copy);
        }
        row.child(Self::render_close(index, item, ctx.palette, ctx.origin, cx))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_action_notice(
        box_view: Stateful<Div>,
        text_el: Stateful<Div>,
        index: usize,
        notice: &Notice,
        item: &NoticeItem,
        action: &NoticeActionButton,
        action_focus: &FocusHandle,
        ctx: NoticeRenderCtx,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let text_box = div()
            .id(format!("notice-text-scroll-{}", notice.id))
            .flex_shrink(NOTICE_TEXT_SHRINK)
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .child(text_el);
        let controls = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(theme::CONTENT_GAP))
            .child(Self::render_action(
                index,
                &notice.id,
                action,
                action_focus,
                ctx,
                cx,
            ))
            .child(Self::render_close(index, item, ctx.palette, ctx.origin, cx));
        box_view
            .flex()
            .flex_col()
            .max_h(px(ctx.max_height))
            .child(text_box)
            .child(controls)
    }
}

fn render_message_copy(
    index: usize,
    notice_id: &str,
    copy_text: String,
    copy_focus: &FocusHandle,
    palette: Palette,
    origin: FocusOrigin,
    cx: &mut Context<NoticeHost>,
) -> Stateful<Div> {
    let copy = div()
        .id(format!("notice-copy-{notice_id}"))
        .flex_none()
        .role(Role::Button)
        .aria_label(crate::composer_texts::COPY_MESSAGE_ARIA_LABEL)
        .debug_selector(move || format!("notice-copy-{index}"))
        .on_click(cx.listener(move |_this, _: &ClickEvent, _window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
        }))
        .child(crate::composer_texts::COPY_MESSAGE_LABEL);
    let look = ControlLook::borderless_button(palette, origin, true);
    apply_control_look(copy, Some(copy_focus), look)
}

impl Render for NoticeHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let (width, max_height) = notice_box_bounds(
            viewport.width.as_f32(),
            viewport.height.as_f32(),
            theme::NOTICE_MAX_WIDTH,
            theme::NOTICE_TOP,
            theme::NOTICE_RIGHT_GAP,
            theme::CONTENT_GAP,
        );
        let render_ctx = NoticeRenderCtx {
            palette: theme::palette_for(cx),
            origin: window_focus_origin(window, cx),
            max_height,
        };
        let rows: Vec<AnyElement> = self
            .list
            .notices()
            .iter()
            .zip(self.items.iter())
            .enumerate()
            .map(|(index, (notice, item))| {
                self.render_notice(index, notice, item, render_ctx, cx)
                    .into_any_element()
            })
            .collect();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("shared-notice-host")
                    .debug_selector(|| "notice-host".to_string())
                    .absolute()
                    .top(px(theme::NOTICE_TOP))
                    .right(px(theme::NOTICE_RIGHT_GAP))
                    .w(px(width))
                    .max_h(px(max_height))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(theme::CONTENT_GAP))
                    .children(rows),
            )
            .into_any_element()
    }
}

fn notice_role(kind: NoticeKind) -> Role {
    match kind {
        NoticeKind::Info | NoticeKind::Success => Role::Status,
        NoticeKind::Warning | NoticeKind::Error => Role::Alert,
    }
}
