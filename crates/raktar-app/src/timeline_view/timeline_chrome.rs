//! Timeline chrome layers: notice, body, loading note, link hint and scroll control.

use gpui::{
    App, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement, Styled,
    Subscription, Window, div, px,
};

use super::TimelineView;
use crate::control_look_rule::FocusOrigin;
use crate::message_text_inline::render_link_hint;
use crate::message_text_view::{MessageTextEvent, MessageTextView};
use crate::texts;
use crate::theme::{SCROLL_BAR_HIT_WIDTH, TIMELINE_SCROLL_INSET, Theme};
use crate::timeline_row_view::{
    copy_notice_line, note_line, notice_close_button, scroll_to_end_button,
};
use crate::timeline_view::FocusMap;
use crate::timeline_view_parts::{
    centered_note, ensure_focus_in, focus_handle, note_row, note_text,
};
/// Event emitted when a person activates a path reference inside a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPathReference {
    pub path: String,
    pub line: Option<u32>,
}

impl EventEmitter<OpenPathReference> for TimelineView {}

impl TimelineView {
    pub(super) fn subscribe_message_text(
        &self,
        source: &Entity<MessageTextView>,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe(
            source,
            |view, source, event: &MessageTextEvent, cx| match event {
                MessageTextEvent::OpenPath { path, line } => {
                    cx.emit(OpenPathReference {
                        path: path.clone(),
                        line: *line,
                    });
                }
                MessageTextEvent::OpenUrlFailed { reason } => {
                    cx.emit(super::TimelineEvent::OpenUrlFailed(reason.clone()));
                }
                MessageTextEvent::HoverChanged => {
                    let id = source.entity_id();
                    let hovered = source.read(cx).has_hovered_link();
                    view.chrome.hovered_link_sources.retain(|weak| {
                        weak.upgrade()
                            .is_some_and(|entity| entity.entity_id() != id)
                    });
                    if hovered {
                        view.chrome.hovered_link_sources.push(source.downgrade());
                    }
                    cx.notify();
                }
            },
        )
    }

    pub(super) fn timeline_inner_container(&self, weak: &gpui::WeakEntity<Self>) -> gpui::Div {
        let free_focus = self.free_focus.clone();
        let clear_weak = weak.clone();
        div()
            .debug_selector(|| "timeline-list".to_string())
            .relative()
            .flex()
            .flex_col()
            .size_full()
            // Keep K4: a press in empty timeline space never moves focus to container_focus.
            .on_any_mouse_down(move |_event, window, cx| {
                if !window.default_prevented() {
                    if let Some(free) = free_focus.as_ref() {
                        window.focus(free, cx);
                    }
                    let _ = clear_weak.update(cx, |view, cx| view.clear_text_selection(cx));
                    window.prevent_default();
                }
            })
    }

    pub(super) fn add_notice(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        focus_origin: FocusOrigin,
        notice: Option<String>,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
    ) -> gpui::Div {
        if let Some(reason) = notice {
            let close = focus_handle(focus, "notice-close")
                .map(|handle| notice_close_button(theme, focus_origin, &handle, weak))
                .unwrap_or_else(|| div().into_any_element());
            root = root.child(copy_notice_line(theme, &reason, close));
        }
        root
    }

    pub(super) fn add_body(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        list_el: gpui::List,
    ) -> gpui::Div {
        if self.model.shows_empty_note() {
            root = root.child(centered_note(
                theme,
                "timeline-empty",
                texts::TIMELINE_EMPTY_NOTE,
            ));
        } else {
            root = root.child(
                div()
                    .debug_selector(|| "timeline-body".to_string())
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .child(list_el)
                    .child(self.scroll_bar.clone()),
            );
        }
        root
    }

    pub(super) fn add_note(&self, mut root: gpui::Div, theme: &Theme) -> gpui::Div {
        if let Some(text) = self.chrome.note.map(note_text) {
            root = root.child(note_row(note_line(theme, "timeline-note", text)));
        }
        root
    }

    pub(super) fn add_scroll_control(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        focus_origin: FocusOrigin,
        show_scroll: bool,
        focus: &FocusMap,
        weak: &gpui::WeakEntity<Self>,
    ) -> gpui::Div {
        if show_scroll && let Some(handle) = focus_handle(focus, "scroll-end") {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(TIMELINE_SCROLL_INSET))
                    .right(px(TIMELINE_SCROLL_INSET + SCROLL_BAR_HIT_WIDTH))
                    .child(scroll_to_end_button(theme, focus_origin, &handle, weak)),
            );
        }
        root
    }

    pub(super) fn ensure_controls(
        &self,
        focus: &FocusMap,
        cx: &mut Context<Self>,
        notice: bool,
        scroll: bool,
    ) {
        if scroll {
            let _ = ensure_focus_in(focus, "scroll-end", cx);
        } else {
            focus.borrow_mut().remove("scroll-end");
        }
        if notice {
            let _ = ensure_focus_in(focus, "notice-close", cx);
        } else {
            focus.borrow_mut().remove("notice-close");
        }
    }

    pub(super) fn add_link_hint(
        &self,
        mut root: gpui::Div,
        theme: &Theme,
        window: &Window,
        cx: &App,
    ) -> gpui::Div {
        if let Some(hint) = self.active_link_hint(window, cx) {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(TIMELINE_SCROLL_INSET))
                    .left(px(TIMELINE_SCROLL_INSET))
                    .child(render_link_hint(&hint, theme.palette)),
            );
        }
        root
    }

    fn active_link_hint(&self, window: &Window, cx: &App) -> Option<String> {
        for weak in &self.chrome.hovered_link_sources {
            if let Some(source) = weak.upgrade() {
                self.frame_work.add_link_sources_checked(1);
                if let Some(hint) = source.read(cx).active_link_hint(window) {
                    return Some(hint);
                }
            }
        }
        if !self.container_focus.contains_focused(window, cx)
            || self.container_focus.is_focused(window)
        {
            return None;
        }
        self.focused_link_hint(window, cx)
    }

    fn focused_link_hint(&self, window: &Window, cx: &App) -> Option<String> {
        let cached = self.chrome.focused_link_source.borrow().clone();
        if let Some(weak) = cached
            && let Some(source) = weak.upgrade()
        {
            self.frame_work.add_link_sources_checked(1);
            if let Some(hint) = source.read(cx).active_link_hint(window) {
                return Some(hint);
            }
        }
        let rows = self.rows.borrow();
        for row_idx in self.visible_row_indices() {
            let Some(row) = rows.get(row_idx) else {
                continue;
            };
            if let Some(state) = self.text_sources.get(row.item_id()) {
                self.frame_work.add_link_sources_checked(1);
                if let Some(hint) = state.source.read(cx).active_link_hint(window) {
                    *self.chrome.focused_link_source.borrow_mut() = Some(state.source.downgrade());
                    return Some(hint);
                }
            }
        }
        for reasoning in self.tool_views.reasoning.values() {
            self.frame_work.add_link_sources_checked(1);
            if let Some(hint) = reasoning.entity.read(cx).active_link_hint(window) {
                *self.chrome.focused_link_source.borrow_mut() = Some(reasoning.entity.downgrade());
                return Some(hint);
            }
        }
        *self.chrome.focused_link_source.borrow_mut() = None;
        None
    }
}
