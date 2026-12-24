use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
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

struct NoticeItem {
    id: String,
    close_focus: FocusHandle,
    copy_focus: Option<FocusHandle>,
    _focus_in: Subscription,
    _focus_out: Subscription,
    _copy_focus_in: Option<Subscription>,
    _copy_focus_out: Option<Subscription>,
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
    timer_generation: u64,
    clock: ElapsedClock,
    _activation: Subscription,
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
            timer_generation: 0,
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
            stops.push(item.close_focus.clone());
        }
        stops
    }

    pub fn push(&mut self, notice: Notice, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let pause = self.pause.clone();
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

    fn ensure_item(&mut self, notice: &Notice, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.items.iter().position(|item| item.id == notice.id) {
            let item = self.items.remove(index);
            self.items.insert(0, item);
            return;
        }
        let close_focus = control_focus_handle(cx);
        let enter_id = notice.id.clone();
        let focus_in = cx.on_focus_in(&close_focus, window, move |this, _window, cx| {
            this.set_pause(enter_id.clone(), true, true, cx);
        });
        let leave_id = notice.id.clone();
        let focus_out = cx.on_blur(&close_focus, window, move |this, _window, cx| {
            this.set_pause(leave_id.clone(), false, true, cx);
        });
        let (copy_focus, copy_focus_in, copy_focus_out) = if notice.copy_text.is_some() {
            let handle = control_focus_handle(cx);
            let enter_id = notice.id.clone();
            let focus_in = cx.on_focus_in(&handle, window, move |this, _window, cx| {
                this.set_pause(enter_id.clone(), true, true, cx);
            });
            let leave_id = notice.id.clone();
            let focus_out = cx.on_blur(&handle, window, move |this, _window, cx| {
                this.set_pause(leave_id.clone(), false, true, cx);
            });
            (Some(handle), Some(focus_in), Some(focus_out))
        } else {
            (None, None, None)
        };
        self.items.insert(
            0,
            NoticeItem {
                id: notice.id.clone(),
                close_focus,
                copy_focus,
                _focus_in: focus_in,
                _focus_out: focus_out,
                _copy_focus_in: copy_focus_in,
                _copy_focus_out: copy_focus_out,
            },
        );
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

    fn render_notice(
        index: usize,
        notice: &Notice,
        item: &NoticeItem,
        palette: Palette,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = notice.id.clone();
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
            .bg(rgb(palette.panel))
            .text_color(rgb(palette.foreground))
            .child(div().flex_1().min_w(px(0.0)).child(notice.text.clone()));
        if let (Some(copy_text), Some(copy_focus)) =
            (notice.copy_text.clone(), item.copy_focus.as_ref())
        {
            let copy = div()
                .id(format!("notice-copy-{}", notice.id))
                .flex_none()
                .role(Role::Button)
                .aria_label(crate::composer_texts::COPY_MESSAGE_ARIA_LABEL)
                .debug_selector(move || format!("notice-copy-{index}"))
                .on_click(cx.listener(move |_this, _: &ClickEvent, _window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                }))
                .child(crate::composer_texts::COPY_MESSAGE_LABEL);
            let look = ControlLook::borderless_button(palette, origin, true);
            row = row.child(apply_control_look(copy, Some(copy_focus), look));
        }
        row.child(Self::render_close(index, item, palette, origin, cx))
    }
}

impl Render for NoticeHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette_for(cx);
        let origin = window_focus_origin(window, cx);
        let rows: Vec<AnyElement> = self
            .list
            .notices()
            .iter()
            .zip(self.items.iter())
            .enumerate()
            .map(|(index, (notice, item))| {
                Self::render_notice(index, notice, item, palette, origin, cx).into_any_element()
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
}

impl Render for StandingNoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette_for(cx);
        let origin = window_focus_origin(window, cx);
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
            .child(self.text.clone());
        if let Some(retry) = &self.retry {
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
                    move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                        action(event, window, cx)
                    },
                )
                .child(retry.label.clone());
            let look = ControlLook::button(palette, origin, true);
            row = row.child(apply_control_look(button, Some(&retry.focus), look));
        }
        row
    }
}

fn notice_role(kind: NoticeKind) -> Role {
    match kind {
        NoticeKind::Info | NoticeKind::Success => Role::Status,
        NoticeKind::Warning | NoticeKind::Error => Role::Alert,
    }
}
