//! Timeline scroll keys, wheel handling and follow updates of spec 08 B67 and spec 11 B75.

use gpui::{App, Context, KeyDownEvent, ListAlignment, ListOffset, ListState, Window, px};

use super::TimelineView;
use super::timeline_bar::{list_scroll_metrics, visible_measured_rows};
use crate::composer_model::{KeyModifiers, ScrollAction};
use crate::scroll_bar_view::{ScrollMetrics, scroll_focus};
use crate::scroll_keys_model::{
    ScrollFocus, ScrollKeyStep, part_scroll_key_step, scale_scroll_step,
};
use crate::theme::{TIMELINE_END_BAND, TIMELINE_ROW_HEIGHT_HINT};
use crate::timeline_go_to_start::{GoToStartAction, GoToStartCancelReason};
use crate::timeline_scroll_model::{
    KeyScrollTarget, PersonScrollKind, TimelineFollowUpdate, average_row_height,
    follow_update_for_scroll, should_auto_load_older, step_scroll_down, step_scroll_up,
};
use crate::timeline_view_parts::distance_from_end;

// Keeps Home and End valid when the viewport height is not yet measured.
const FALLBACK_KEY_PART_HEIGHT: f32 = 1.0;
const SMALL_UP_STEP_MULTIPLIER: f32 = 2.0;
const EXTRA_JUMP_GUARD_ROWS: usize = 2;

impl TimelineView {
    pub(super) fn new_scroll_list(cx: &mut Context<Self>) -> ListState {
        let list = ListState::new(0, ListAlignment::Top, px(TIMELINE_END_BAND))
            .with_uniform_item_height(px(TIMELINE_ROW_HEIGHT_HINT));
        let weak = cx.weak_entity();
        let state = list.clone();
        list.set_scroll_handler(move |_event, window, cx| {
            let state = state.clone();
            let weak = weak.clone();
            window.defer(cx, move |_window, cx| {
                let _ = weak.update(cx, |view, cx| view.on_list_scrolled(&state, cx));
            });
        });
        list
    }

    pub(super) fn clear_held_place(&mut self) {
        self.pending_place = None;
        self.pinned_to_end = false;
        self.clear_pending_anchor_gap();
    }

    pub(super) fn scroll_metrics(&self) -> ScrollMetrics {
        list_scroll_metrics(&self.list)
    }

    pub(super) fn settle_pending_follow(&mut self, cx: &mut Context<Self>) {
        if !self.scroll.pending_follow_check {
            return;
        }
        self.scroll.pending_follow_check = false;
        let before = (
            self.model.follow().is_following(),
            self.model.follow().shows_scroll_to_end(),
        );
        let distance = distance_from_end(&self.list, self.list_item_count());
        self.model.person_scrolled(distance);
        let after = (
            self.model.follow().is_following(),
            self.model.follow().shows_scroll_to_end(),
        );
        if after != before {
            cx.notify();
        }
    }

    pub(super) fn record_person_scroll(
        &mut self,
        kind: PersonScrollKind,
        notify_bar: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = cancel_reason_for_scroll(kind) {
            self.cancel_go_to_start(reason);
        }
        self.clear_held_place();
        match follow_update_for_scroll(kind) {
            TimelineFollowUpdate::JumpToEnd => {
                self.scroll.pending_follow_check = false;
                self.model.jump_to_end();
            }
            TimelineFollowUpdate::StopFollow => {
                self.scroll.pending_follow_check = false;
                self.model.person_scrolled(f32::INFINITY);
            }
            TimelineFollowUpdate::DeferAfterLayout => {
                self.scroll.pending_follow_check = true;
            }
        }
        if should_auto_load_older(kind) {
            self.maybe_auto_load_older_current(cx);
        }
        if notify_bar {
            self.notify_scroll_bar(cx);
        }
        cx.notify();
    }

    pub(super) fn notify_scroll_bar(&self, cx: &mut Context<Self>) {
        let bar_id = self.scroll_bar.entity_id();
        let app: &mut App = cx;
        app.notify(bar_id);
    }

    pub(super) fn scroll_to_start_item(&mut self) {
        self.clear_pending_anchor_gap();
        if self.list_item_count() > 0 {
            self.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.0),
            });
        }
    }

    pub(crate) fn has_text_selection(&self, cx: &App) -> bool {
        self.text_sources
            .values()
            .any(|source| source.source.read_with(cx, |view, _| view.has_selection()))
    }

    pub(crate) fn early_message_id(&self) -> Option<String> {
        self.model.early().map(|early| early.message_id.clone())
    }

    pub(crate) fn on_viewport_changed(&mut self, cx: &mut Context<Self>) {
        self.clear_pending_anchor_gap();
        if self.should_hold_end() && self.list_item_count() > 0 {
            self.list.scroll_to_end();
        }
        cx.notify();
    }

    pub(crate) fn adjust_for_notice(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.clear_pending_anchor_gap();
        if self.should_hold_end() {
            if self.list_item_count() > 0 {
                self.list.scroll_to_end();
            }
        } else if delta.abs() > f32::EPSILON {
            self.list.scroll_by(px(delta));
        }
        cx.notify();
    }

    pub(crate) fn apply_composer_scroll(
        &mut self,
        action: ScrollAction,
        is_held: bool,
        cx: &mut Context<Self>,
    ) {
        let key = match action {
            ScrollAction::PageUp => "pageup",
            ScrollAction::PageDown => "pagedown",
            ScrollAction::Home => "home",
            ScrollAction::End => "end",
            ScrollAction::Leave => return,
        };
        let _ = self.scroll_by_key(key, KeyModifiers::default(), is_held, cx);
    }

    pub(super) fn on_timeline_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if scroll_focus(window, cx) != ScrollFocus::Part {
            self.scroll.hold.reset();
            return;
        }
        let modifiers = KeyModifiers {
            shift: event.keystroke.modifiers.shift,
            alt: event.keystroke.modifiers.alt,
            control: event.keystroke.modifiers.control,
            platform: event.keystroke.modifiers.platform,
            function: event.keystroke.modifiers.function,
        };
        if self.scroll_by_key(event.keystroke.key.as_str(), modifiers, event.is_held, cx) {
            cx.stop_propagation();
        }
    }

    pub(crate) fn scroll_by_key(
        &mut self,
        key: &str,
        modifiers: KeyModifiers,
        is_held: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let metrics = self.scroll_metrics();
        if metrics.content_height <= metrics.part_height
            && !self.can_short_content_key(key, modifiers)
        {
            self.scroll.hold.reset();
            return false;
        }
        let step_height = if matches!(key, "home" | "end") && metrics.part_height <= 0.0 {
            FALLBACK_KEY_PART_HEIGHT
        } else {
            metrics.part_height
        };
        let Some(step) = part_scroll_key_step(key, step_height, ScrollFocus::Part, modifiers)
        else {
            self.scroll.hold.reset();
            return false;
        };
        let now_ms = u64::try_from(self.now(cx).as_millis()).unwrap_or(u64::MAX);
        let multiplier = self.scroll.hold.multiplier(key, is_held, now_ms);
        self.apply_scroll_step(scale_scroll_step(step, multiplier), cx);
        true
    }

    fn can_short_content_key(&self, key: &str, modifiers: KeyModifiers) -> bool {
        if modifiers.any() {
            return false;
        }
        match key {
            "home" => self.model.history_phase().is_visible(),
            "end" => !self.model.follow().is_following() || self.scroll.go_to_start.is_active(),
            _ => false,
        }
    }

    fn apply_scroll_step(&mut self, step: ScrollKeyStep, cx: &mut Context<Self>) {
        match step {
            ScrollKeyStep::Move(delta) => {
                self.cancel_go_to_start(GoToStartCancelReason::Key);
                self.move_list_by_key(delta);
                let kind = if delta < 0.0 {
                    PersonScrollKind::MovedUp
                } else {
                    PersonScrollKind::MovedDown
                };
                self.record_person_scroll(kind, true, cx);
            }
            ScrollKeyStep::Start => self.start_go_to_start(cx),
            ScrollKeyStep::End => {
                self.cancel_go_to_start(GoToStartCancelReason::End);
                self.jump_to_end(cx);
            }
        }
    }

    fn move_list_by_key(&mut self, delta: f32) {
        let count = self.list_item_count();
        if count == 0 || !delta.is_finite() || delta == 0.0 {
            return;
        }
        let top = self.list.logical_scroll_top();
        let top_offset = top.offset_in_item.as_f32().max(0.0);
        let measured = visible_measured_rows(&self.list);
        let avg_h = average_row_height(&measured);
        if delta < 0.0 {
            let up = -delta;
            let row_target = step_scroll_up(top.item_ix, top_offset, up, avg_h);
            if top_offset < up && top.item_ix > 0 && up <= avg_h * SMALL_UP_STEP_MULTIPLIER {
                let max_jump = ((up - top_offset) / avg_h).ceil() as usize + EXTRA_JUMP_GUARD_ROWS;
                self.list.scroll_by(px(delta));
                let after = self.list.logical_scroll_top();
                if top.item_ix.saturating_sub(after.item_ix) <= max_jump {
                    return;
                }
            }
            self.apply_key_scroll_target(row_target);
        } else {
            let target = step_scroll_down(count, top.item_ix, top_offset, delta, &measured, avg_h);
            self.apply_key_scroll_target(target);
        }
    }

    fn apply_key_scroll_target(&mut self, target: KeyScrollTarget) {
        match target {
            KeyScrollTarget::End => self.list.scroll_to_end(),
            KeyScrollTarget::Offset {
                item_ix,
                offset_in_item,
            } => {
                let count = self.list_item_count();
                if count > 0 {
                    self.list.scroll_to(ListOffset {
                        item_ix: item_ix.min(count.saturating_sub(1)),
                        offset_in_item: px(offset_in_item.max(0.0)),
                    });
                }
            }
        }
    }

    fn start_go_to_start(&mut self, cx: &mut Context<Self>) {
        self.scroll_to_start_item();
        self.record_person_scroll(PersonScrollKind::GoToStart, false, cx);
        let phase = self.model.history_phase();
        let action =
            self.scroll
                .go_to_start
                .start(phase.token(), phase.is_loading(), phase.is_failed());
        match action {
            GoToStartAction::RequestNextPage => self.request_next_history_page_for_home(cx),
            GoToStartAction::ScrollToFirstItem => self.scroll_to_start_item(),
            GoToStartAction::None => {}
        }
        self.notify_scroll_bar(cx);
        cx.notify();
    }
}

const fn cancel_reason_for_scroll(kind: PersonScrollKind) -> Option<GoToStartCancelReason> {
    match kind {
        PersonScrollKind::JumpToEnd | PersonScrollKind::AtEnd => Some(GoToStartCancelReason::End),
        PersonScrollKind::MovedUp | PersonScrollKind::MovedDown | PersonScrollKind::AtTop => {
            Some(GoToStartCancelReason::Key)
        }
        PersonScrollKind::GoToStart => None,
    }
}
