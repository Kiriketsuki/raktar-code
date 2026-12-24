use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::notice_copy::{
    NoticeCopyControlProps, SelectableNoticeTextActions, SelectableNoticeTextProps,
    render_notice_copy_control, render_selectable_notice_text,
};
use crate::notice_copy_rule::{
    COPY_REASON_ARIA_LABEL, NOTICE_COPIED_DURATION, NoticeCopyFeedback, NoticeTextSelection,
};
use crate::notices::{Notice, NoticeKind, NoticeList, NoticePause};
use crate::shared_texts::{CLOSE_NOTICE_LABEL, CLOSE_NOTICE_TEXT};
use crate::theme::{self, Palette};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, BackgroundExecutor, ClickEvent, ClipboardItem, Context, Div, EventEmitter,
    FocusHandle, HoverListenerMode, Role, SharedString, Stateful, Subscription, Window, div, px,
    rgb,
};
use std::rc::Rc;
use std::time::Duration;

type ElapsedClock = Box<dyn Fn(&BackgroundExecutor) -> Duration>;
type NoticeAction = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

const STANDING_TEXT_ID: &str = "standing-notice-text";

struct NoticeItem {
    id: String,
    close_focus: FocusHandle,
    copy_focus: Option<FocusHandle>,
    reason_copy_focus: Option<FocusHandle>,
    text_focus: FocusHandle,
    _focus_in: Subscription,
    _focus_out: Subscription,
    _text_focus_in: Subscription,
    _text_focus_out: Subscription,
    _copy_focus_in: Option<Subscription>,
    _copy_focus_out: Option<Subscription>,
    _reason_copy_focus_in: Option<Subscription>,
    _reason_copy_focus_out: Option<Subscription>,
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
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeDismissed {
    pub id: String,
}

impl EventEmitter<NoticeDismissed> for NoticeHost {}

pub struct NoticeHost {
    list: NoticeList,
    items: Vec<NoticeItem>,
    pause: NoticePause,
    copy_feedback: NoticeCopyFeedback,
    selection: NoticeTextSelection,
    timer_generation: u64,
    copy_timer_generation: u64,
    clock: ElapsedClock,
    _activation: Subscription,
}

#[derive(Clone, Copy)]
struct NoticeRenderCtx {
    palette: Palette,
    origin: FocusOrigin,
    now: Duration,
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
            copy_timer_generation: 0,
            clock,
            _activation: activation,
        }
    }

    pub fn notices(&self) -> &[Notice] {
        self.list.notices()
    }

    pub fn tab_stops(&self) -> Vec<FocusHandle> {
        let mut stops = Vec::new();
        for item in &self.items {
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
        self.list = self.list.clone().remove(id);
        self.prune_items();
        self.schedule_timer(cx);
        cx.emit(NoticeDismissed { id: id.to_string() });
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
        cx.write_to_clipboard(ClipboardItem::new_string(reason));
        let now = self.now(cx);
        self.copy_feedback.mark_copied(id, now);
        self.schedule_copy_timer(cx);
        cx.notify();
    }

    fn schedule_copy_timer(&mut self, cx: &mut Context<Self>) {
        self.copy_timer_generation = self.copy_timer_generation.wrapping_add(1);
        let generation = self.copy_timer_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_COPIED_DURATION).await;
            let updated = this.update(cx, |this, cx| {
                if this.copy_timer_generation == generation {
                    let now = this.now(cx);
                    if this.copy_feedback.expire(now) {
                        cx.notify();
                    }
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

    fn update_item_buttons(
        item: &mut NoticeItem,
        id: &str,
        needs_copy: bool,
        needs_reason_copy: bool,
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
    }

    fn ensure_item(&mut self, notice: &Notice, window: &mut Window, cx: &mut Context<Self>) {
        let needs_copy = notice.copy_text.is_some();
        let needs_reason_copy = notice.copy_reason().is_some();
        if let Some(index) = self.items.iter().position(|item| item.id == notice.id) {
            let mut item = self.items.remove(index);
            Self::update_item_buttons(
                &mut item,
                &notice.id,
                needs_copy,
                needs_reason_copy,
                window,
                cx,
            );
            self.items.insert(0, item);
            return;
        }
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
        self.items.insert(
            0,
            NoticeItem {
                id: notice.id.clone(),
                close_focus,
                copy_focus,
                reason_copy_focus,
                text_focus,
                _focus_in: focus_in,
                _focus_out: focus_out,
                _text_focus_in: text_focus_in,
                _text_focus_out: text_focus_out,
                _copy_focus_in: copy_focus_in,
                _copy_focus_out: copy_focus_out,
                _reason_copy_focus_in: reason_copy_focus_in,
                _reason_copy_focus_out: reason_copy_focus_out,
            },
        );
    }

    fn text_actions(
        &self,
        id: String,
        text: String,
        cx: &Context<Self>,
    ) -> SelectableNoticeTextActions {
        let weak_begin = cx.weak_entity();
        let begin_id = id.clone();
        let begin_text = text.clone();
        let weak_extend = cx.weak_entity();
        let extend_id = id.clone();
        let extend_text = text.clone();
        let weak_finish = cx.weak_entity();
        let weak_copy = cx.weak_entity();
        SelectableNoticeTextActions {
            on_begin: Rc::new(move |offset, _window, cx| {
                let _ = weak_begin.update(cx, |this, cx| {
                    this.selection.begin(&begin_id, offset, &begin_text);
                    cx.notify();
                });
            }),
            on_extend: Rc::new(move |offset, _window, cx| {
                let _ = weak_extend.update(cx, |this, cx| {
                    if this.selection.extend(&extend_id, offset, &extend_text) {
                        cx.notify();
                    }
                });
            }),
            on_finish: Rc::new(move |_window, cx| {
                let _ = weak_finish.update(cx, |this, _cx| {
                    this.selection.finish();
                });
            }),
            on_copy: Rc::new(move |_window, cx| {
                let _ = weak_copy.update(cx, |this, cx| {
                    if let Some(selected) = this.selection.selected_text(&id, &text) {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                        cx.stop_propagation();
                    }
                });
            }),
        }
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
            copied: self.copy_feedback.is_copied(&notice.id, ctx.now),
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

    fn render_notice(
        &self,
        index: usize,
        notice: &Notice,
        item: &NoticeItem,
        ctx: NoticeRenderCtx,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = notice.id.clone();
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
        let mut row = div()
            .id(format!("notice-row-{}", notice.id))
            .role(notice_role(notice.kind))
            .aria_label(notice.text.clone())
            .debug_selector(move || format!("notice-item-{index}"))
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                this.set_pause(id.clone(), *hovered, false, cx);
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .flex()
            .justify_between()
            .items_center()
            .gap(px(theme::CONTENT_GAP))
            .bg(rgb(ctx.palette.panel))
            .text_color(rgb(ctx.palette.foreground))
            .child(text_el);
        if let Some(copy) = self.render_copy_slot(index, notice, item, ctx, cx) {
            row = row.child(copy);
        }
        row.child(Self::render_close(index, item, ctx.palette, ctx.origin, cx))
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
        let render_ctx = NoticeRenderCtx {
            palette: theme::palette_for(cx),
            origin: window_focus_origin(window, cx),
            now: self.now(cx),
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
                    .w(px(theme::NOTICE_MAX_WIDTH))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .into_any_element()
    }
}

pub struct StandingNoticeView {
    kind: NoticeKind,
    text: String,
    retry: Option<StandingNoticeRetry>,
    text_focus: Option<FocusHandle>,
    selection: NoticeTextSelection,
}

struct StandingNoticeRetry {
    focus: FocusHandle,
    label: SharedString,
    aria_label: SharedString,
    on_click: NoticeAction,
}

impl StandingNoticeView {
    pub fn new(kind: NoticeKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
            retry: None,
            text_focus: None,
            selection: NoticeTextSelection::new(),
        }
    }

    pub fn with_retry(
        mut self,
        focus: FocusHandle,
        label: impl Into<SharedString>,
        aria_label: impl Into<SharedString>,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let callback: NoticeAction = Rc::new(on_click);
        self.retry = Some(StandingNoticeRetry {
            focus,
            label: label.into(),
            aria_label: aria_label.into(),
            on_click: callback,
        });
        self
    }

    fn text_actions(&self, cx: &Context<Self>) -> SelectableNoticeTextActions {
        let weak_begin = cx.weak_entity();
        let begin_text = self.text.clone();
        let weak_extend = cx.weak_entity();
        let extend_text = self.text.clone();
        let weak_finish = cx.weak_entity();
        let weak_copy = cx.weak_entity();
        let copy_text = self.text.clone();
        SelectableNoticeTextActions {
            on_begin: Rc::new(move |offset, _window, cx| {
                let _ = weak_begin.update(cx, |this, cx| {
                    this.selection.begin(STANDING_TEXT_ID, offset, &begin_text);
                    cx.notify();
                });
            }),
            on_extend: Rc::new(move |offset, _window, cx| {
                let _ = weak_extend.update(cx, |this, cx| {
                    if this
                        .selection
                        .extend(STANDING_TEXT_ID, offset, &extend_text)
                    {
                        cx.notify();
                    }
                });
            }),
            on_finish: Rc::new(move |_window, cx| {
                let _ = weak_finish.update(cx, |this, _cx| {
                    this.selection.finish();
                });
            }),
            on_copy: Rc::new(move |_window, cx| {
                let _ = weak_copy.update(cx, |this, cx| {
                    if let Some(selected) =
                        this.selection.selected_text(STANDING_TEXT_ID, &copy_text)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected.to_string()));
                        cx.stop_propagation();
                    }
                });
            }),
        }
    }
}

impl Render for StandingNoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette_for(cx);
        let origin = window_focus_origin(window, cx);
        let text_focus = self
            .text_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let text_el = render_selectable_notice_text(
            SelectableNoticeTextProps {
                id: STANDING_TEXT_ID.to_string(),
                debug_id: STANDING_TEXT_ID.to_string(),
                text: self.text.clone(),
                selection: self.selection.selected_range(STANDING_TEXT_ID, &self.text),
                palette,
                focus: &text_focus,
                single_line: false,
            },
            self.text_actions(cx),
        );
        let mut row = div()
            .id("standing-notice")
            .role(notice_role(self.kind))
            .aria_label(self.text.clone())
            .debug_selector(|| "standing-notice".to_string())
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .gap(px(theme::CONTENT_GAP))
            .px(px(theme::CONTROL_PADDING_X))
            .py(px(theme::CONTROL_PADDING_Y))
            .bg(rgb(palette.panel))
            .border_b_1()
            .border_color(rgb(palette.border))
            .text_color(rgb(palette.foreground))
            .child(text_el);
        if let Some(retry) = &self.retry {
            row = row.child(render_standing_retry(retry, palette, origin));
        }
        row
    }
}

fn render_standing_retry(
    retry: &StandingNoticeRetry,
    palette: Palette,
    origin: FocusOrigin,
) -> Stateful<Div> {
    let action = Rc::clone(&retry.on_click);
    let button = div()
        .id("standing-notice-retry")
        .debug_selector(|| "standing-notice-retry".to_string())
        .role(Role::Button)
        .aria_label(retry.aria_label.clone())
        .flex()
        .items_center()
        .justify_center()
        .px(px(theme::CONTROL_PADDING_X))
        .py(px(theme::CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| action(event, window, cx),
        )
        .child(retry.label.clone());
    apply_control_look(
        button,
        Some(&retry.focus),
        ControlLook::button(palette, origin, true),
    )
}

fn notice_role(kind: NoticeKind) -> Role {
    match kind {
        NoticeKind::Info | NoticeKind::Success => Role::Status,
        NoticeKind::Warning | NoticeKind::Error => Role::Alert,
    }
}
