//! Main window Tab stepping, overlay/modal Tab traps, sidebar scroll-into-view and B73 recovery.

use std::ops::Range;

use gpui::{Context, FocusHandle, KeyDownEvent, ScrollStrategy, Window};

use crate::control_look::{
    cycle_focus_handles, handle_window_tab, is_plain_tab_key, record_keyboard_focus_step,
    record_recovery_fallback_handle, sync_focus_origin,
};
use crate::control_look_rule::{
    FocusArea, RecoveryAvailability, RecoveryTarget, focus_recovery_target,
    nearest_visible_row_index,
};
use crate::main_window::MainWindow;
use crate::sidebar_frame::SidebarMode;
use crate::text_field::text_field_composition_open;
use crate::theme::SIDEBAR_ROW_HEIGHT;
use crate::thread_list_view::thread_row_id;
use crate::work_panel_model::WorkPanelPlacement;
use crate::work_panel_view::WORK_PANEL_OVERLAY_ID;

struct SidebarRowEntry {
    row_key: String,
    list_index: usize,
}

impl MainWindow {
    pub(crate) fn record_current_focus(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        if self.last_focused_handle.as_ref() == Some(&focused) {
            return;
        }
        if !focused.is_rendered(window) {
            return;
        }
        self.last_focus_area = self.classify_focus_area(&focused, window, cx);
        self.last_focused_handle = Some(focused);
    }

    pub(crate) fn on_root_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_plain_tab_key(event) || text_field_composition_open(window, cx) {
            return;
        }
        if self.handle_top_open_part_tab(event.keystroke.modifiers.shift, window, cx) {
            cx.stop_propagation();
        }
    }

    pub(crate) fn handle_main_window_tab(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !is_plain_tab_key(event) || text_field_composition_open(window, cx) {
            return false;
        }
        let backwards = event.keystroke.modifiers.shift;
        if self.handle_top_open_part_tab(backwards, window, cx) {
            return true;
        }
        let was_in_sidebar_row = window
            .focused(cx)
            .is_some_and(|handle| self.sidebar_row_position(&handle).is_some());
        if self.step_sidebar_tab(backwards, window, cx) {
            return true;
        }
        if !handle_window_tab(event, window, cx) {
            return false;
        }
        if !was_in_sidebar_row && self.redirect_sidebar_entry_tab(backwards, window, cx) {
            return true;
        }
        self.scroll_focused_sidebar_row_into_view(window, cx);
        true
    }

    pub(crate) fn restore_focus_after_loss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.restore_thread_action_focus(window, cx) {
            self.finish_focus_recovery(window, cx);
            return;
        }
        let sidebar_rows = self.sidebar_interactive_count();
        let settings_open = self.settings_ui.screen.read(cx).is_open();
        let settings_dialog_open = settings_open
            && self
                .settings_ui
                .screen
                .read_with(cx, |screen, cx| screen.dialog_is_open(cx));
        let add_step_open = self.add_step.read(cx).is_open();
        let availability = RecoveryAvailability {
            sidebar_rows,
            has_composer: self.active_composer_focus(cx).is_some(),
            has_work_panel: self.work_panel.panel_focus.is_rendered(window)
                || self.work_panel.toggle_focus.is_rendered(window),
            settings_dialog_open,
            settings_open,
            add_step_open,
        };
        let target = focus_recovery_target(self.last_focus_area, availability);
        if self.apply_recovery_target(target, window, cx) {
            self.finish_focus_recovery(window, cx);
            return;
        }
        if let Some(ancestor) = window.focus_lost_restore_target(cx) {
            window.focus(&ancestor, cx);
            self.finish_focus_recovery(window, cx);
            return;
        }
        if self.root_focus.is_rendered(window) {
            window.focus(&self.root_focus, cx);
            self.finish_focus_recovery(window, cx);
        }
    }

    fn finish_focus_recovery(&self, window: &mut Window, cx: &mut Context<Self>) {
        let fallback = window.focused(cx);
        record_recovery_fallback_handle(fallback, window, cx);
        sync_focus_origin(window, cx);
    }

    fn handle_top_open_part_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.handle_thread_action_tab(backwards, window, cx) {
            return true;
        }
        if self.settings_ui.screen.read(cx).is_open() {
            let notice_stops = self.notice_layer.tab_stops(cx);
            let screen = self.settings_ui.screen.clone();
            return screen.update(cx, |screen, cx| {
                if screen.dialog_is_open(cx) {
                    let (mut stops, container) = screen.dialog_tab_stops(cx);
                    stops.extend(notice_stops);
                    if stops.is_empty() {
                        window.focus(&container, cx);
                        record_keyboard_focus_step(window, cx);
                    } else {
                        let _ = cycle_focus_handles(&stops, backwards, window, cx);
                    }
                    true
                } else {
                    screen.cycle_tab_with_extra(backwards, &notice_stops, window, cx)
                }
            });
        }
        if self.add_step.read(cx).is_open() {
            let notice_stops = self.notice_layer.tab_stops(cx);
            let mut stops = self
                .add_step
                .read_with(cx, |step, cx| step.tab_focus_handles(cx));
            stops.extend(notice_stops);
            if !stops.is_empty() {
                let _ = cycle_focus_handles(&stops, backwards, window, cx);
            }
            return true;
        }
        if let Some(popup) = self.composer.popup.clone()
            && popup.read(cx).is_open()
        {
            return popup.update(cx, |popup, cx| popup.handle_tab(backwards, window, cx));
        }
        self.handle_narrow_overlay_tab(backwards, window, cx)
    }

    fn handle_narrow_overlay_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sidebar_overlay = self.frame.overlay_open();
        let work_panel_overlay =
            self.work_panel_frame_view().placement == WorkPanelPlacement::Overlay;
        if !sidebar_overlay && !work_panel_overlay {
            return false;
        }
        let top_is_work = self
            .open_parts
            .read_with(cx, |state, _| state.top() == Some(WORK_PANEL_OVERLAY_ID));
        if work_panel_overlay && (top_is_work || !sidebar_overlay) {
            return self.cycle_work_panel_overlay_tab(backwards, window, cx);
        }
        self.cycle_sidebar_overlay_tab(backwards, window, cx)
    }

    fn cycle_work_panel_overlay_tab(
        &self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stops = self.work_panel_overlay_tab_stops(window);
        if stops.is_empty() {
            window.focus(&self.work_panel.panel_focus, cx);
            record_keyboard_focus_step(window, cx);
            return true;
        }
        let _ = cycle_focus_handles(&stops, backwards, window, cx);
        true
    }

    fn cycle_sidebar_overlay_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let new_enabled = self.new_thread_enabled(cx);
        let new_focus = self.new_thread_button_focus().clone();
        let settings_focus = self.settings_ui.sidebar_focus.clone();
        let row_count = self.sidebar_interactive_count();
        let focused = window.focused(cx);
        if let Some(ref handle) = focused
            && let Some((index, _)) = self.sidebar_row_position(handle)
        {
            return self.step_inside_sidebar_overlay_rows(
                index,
                backwards,
                new_enabled,
                &new_focus,
                &settings_focus,
                row_count,
                window,
                cx,
            );
        }
        self.step_from_sidebar_overlay_edge(
            focused.as_ref(),
            backwards,
            new_enabled,
            &new_focus,
            &settings_focus,
            row_count,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn step_inside_sidebar_overlay_rows(
        &mut self,
        index: usize,
        backwards: bool,
        new_enabled: bool,
        new_focus: &FocusHandle,
        settings_focus: &FocusHandle,
        row_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let next_index = if backwards {
            index.checked_sub(1)
        } else if index + 1 < row_count {
            Some(index + 1)
        } else {
            None
        };
        if let Some(entry) = next_index.and_then(|next| self.sidebar_entry_at(next)) {
            return self.focus_sidebar_row_and_mark(&entry, window, cx);
        }
        let edge = if backwards {
            if new_enabled {
                new_focus
            } else {
                settings_focus
            }
        } else {
            settings_focus
        };
        window.focus(edge, cx);
        record_keyboard_focus_step(window, cx);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn step_from_sidebar_overlay_edge(
        &mut self,
        focused: Option<&FocusHandle>,
        backwards: bool,
        new_enabled: bool,
        new_focus: &FocusHandle,
        settings_focus: &FocusHandle,
        row_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let first = (row_count > 0).then(|| self.sidebar_entry_at(0)).flatten();
        let last = row_count
            .checked_sub(1)
            .and_then(|idx| self.sidebar_entry_at(idx));
        if focused == Some(new_focus) {
            if backwards {
                window.focus(settings_focus, cx);
                record_keyboard_focus_step(window, cx);
                return true;
            }
            if let Some(first) = first {
                return self.focus_sidebar_row_and_mark(&first, window, cx);
            }
            window.focus(settings_focus, cx);
            record_keyboard_focus_step(window, cx);
            return true;
        }
        if focused == Some(settings_focus) {
            if backwards {
                if let Some(last) = last {
                    return self.focus_sidebar_row_and_mark(&last, window, cx);
                }
                let target = if new_enabled {
                    new_focus
                } else {
                    settings_focus
                };
                window.focus(target, cx);
                record_keyboard_focus_step(window, cx);
                return true;
            }
            if new_enabled {
                window.focus(new_focus, cx);
                record_keyboard_focus_step(window, cx);
                return true;
            }
            if let Some(first) = first {
                return self.focus_sidebar_row_and_mark(&first, window, cx);
            }
            window.focus(settings_focus, cx);
            record_keyboard_focus_step(window, cx);
            return true;
        }
        if backwards {
            window.focus(settings_focus, cx);
            record_keyboard_focus_step(window, cx);
            return true;
        }
        if new_enabled {
            window.focus(new_focus, cx);
            record_keyboard_focus_step(window, cx);
            return true;
        }
        if let Some(first) = first {
            return self.focus_sidebar_row_and_mark(&first, window, cx);
        }
        window.focus(settings_focus, cx);
        record_keyboard_focus_step(window, cx);
        true
    }

    fn classify_focus_area(
        &self,
        focused: &FocusHandle,
        window: &Window,
        cx: &Context<Self>,
    ) -> FocusArea {
        if self.settings_ui.screen.read(cx).is_open() {
            let dialog_open = self
                .settings_ui
                .screen
                .read_with(cx, |screen, cx| screen.dialog_is_open(cx));
            return if dialog_open {
                FocusArea::SettingsDialog
            } else {
                FocusArea::SettingsScreen
            };
        }
        if self.add_step.read(cx).is_open() {
            return FocusArea::AddStepDialog;
        }
        if focused == &self.root_focus {
            return FocusArea::Other;
        }
        if focused == &self.sidebar_toggle_focus
            || focused == &self.minimize_focus
            || focused == &self.maximize_focus
            || focused == &self.close_focus
        {
            return FocusArea::TopBar;
        }
        if self.is_composer_focus(focused, cx) {
            return FocusArea::Composer;
        }
        if focused == self.new_thread_button_focus() || focused == &self.settings_ui.sidebar_focus {
            return FocusArea::SidebarControl;
        }
        if focused == &self.work_panel.toggle_focus
            || self.work_panel.panel_focus.contains_focused(window, cx)
        {
            return FocusArea::WorkPanel;
        }
        if let Some((index, list_index)) = self.sidebar_row_position(focused) {
            return FocusArea::SidebarRow { index, list_index };
        }
        if self.timeline.read(cx).contains_focused(window, cx) {
            return FocusArea::Timeline;
        }
        FocusArea::Other
    }

    fn is_composer_focus(&self, focused: &FocusHandle, cx: &Context<Self>) -> bool {
        if self.active_composer_focus(cx).as_ref() == Some(focused) {
            return true;
        }
        focused == &self.composer.chooser_focus
            || focused == &self.composer.mode_focus
            || focused == &self.composer.send_focus
            || focused == &self.composer.notice_check_focus
            || focused == &self.composer.notice_settings_focus
            || focused == &self.composer.notice_close_focus
            || focused == &self.run_failure.close_focus
            || focused == &self.run_failure.copy_focus
            || focused == &self.stop.emergency_focus
    }

    pub(crate) fn active_composer_focus(&self, cx: &Context<Self>) -> Option<FocusHandle> {
        if !self.route_has_composer() {
            return None;
        }
        self.drafts
            .composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.focus_handle(cx)))
    }

    fn apply_recovery_target(
        &mut self,
        target: RecoveryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match target {
            RecoveryTarget::Composer => self.focus_composer_fallback(window, cx),
            RecoveryTarget::SidebarRow(index) => {
                self.focus_nearest_visible_sidebar_row(index, window, cx)
            }
            RecoveryTarget::SidebarFallback => self.focus_sidebar_fallback(window, cx),
            RecoveryTarget::WorkPanelFallback => self.focus_work_panel_fallback(window, cx),
            RecoveryTarget::TopBarFallback => self.focus_top_bar_fallback(window, cx),
            RecoveryTarget::SettingsDialogFallback => {
                let screen = self.settings_ui.screen.clone();
                screen.update(cx, |screen, cx| screen.focus_dialog_fallback(window, cx))
            }
            RecoveryTarget::SettingsScreenFallback => {
                let screen = self.settings_ui.screen.clone();
                screen.update(cx, |screen, cx| screen.focus_fallback(window, cx))
            }
            RecoveryTarget::AddStepFallback => {
                let step = self.add_step.clone();
                step.update(cx, |step, cx| step.focus_fallback(window, cx))
            }
            RecoveryTarget::AreaOrRoot => false,
        }
    }

    fn focus_composer_fallback(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(handle) = self.active_composer_focus(cx) else {
            return false;
        };
        if !handle.is_rendered(window) {
            return false;
        }
        window.focus(&handle, cx);
        self.last_focus_area = FocusArea::Composer;
        true
    }

    fn focus_nearest_visible_sidebar_row(
        &mut self,
        fallback_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let previous_list_index = match self.last_focus_area {
            FocusArea::SidebarRow { list_index, .. } => list_index,
            _ => self
                .sidebar_list_index_at(fallback_index)
                .unwrap_or(fallback_index),
        };
        let visible = self.sidebar_visible_range();
        let list_indices = self.sidebar_visible_interactive_list_indices(&visible);
        let chosen_list_index = nearest_visible_row_index(
            previous_list_index,
            visible.start,
            visible.end,
            &list_indices,
        )
        .and_then(|pos| list_indices.get(pos).copied());
        if let Some(entry) = chosen_list_index.and_then(|li| self.sidebar_entry_for_list_index(li))
        {
            let handle = self.sidebar_row_focus(entry.row_key, window, cx);
            window.focus(&handle, cx);
            cx.notify();
            return true;
        }
        self.focus_sidebar_fallback(window, cx)
    }

    fn sidebar_visible_range(&self) -> Range<usize> {
        let total = self.sidebar_list_len();
        if total == 0 {
            return 0..0;
        }
        let state = self.thread_list.scroll_handle.0.borrow();
        let base = &state.base_handle;
        let bounds_height = base.bounds().size.height.as_f32();
        if bounds_height <= 0.0 || SIDEBAR_ROW_HEIGHT <= 0.0 {
            return 0..total;
        }
        let scroll_top = (-base.offset().y.as_f32()).max(0.0);
        let start = (scroll_top / SIDEBAR_ROW_HEIGHT).floor() as usize;
        let end = ((scroll_top + bounds_height) / SIDEBAR_ROW_HEIGHT).ceil() as usize;
        start.min(total)..end.min(total)
    }

    fn focus_sidebar_row_entry(
        &mut self,
        entry: Option<&SidebarRowEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entry) = entry else {
            return false;
        };
        let handle = self.sidebar_row_focus(entry.row_key.clone(), window, cx);
        self.thread_list
            .scroll_handle
            .scroll_to_item(entry.list_index, ScrollStrategy::Nearest);
        window.focus(&handle, cx);
        cx.notify();
        true
    }

    fn focus_sidebar_row_and_mark(
        &mut self,
        entry: &SidebarRowEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let moved = self.focus_sidebar_row_entry(Some(entry), window, cx);
        if moved {
            record_keyboard_focus_step(window, cx);
        }
        moved
    }

    fn focus_sidebar_fallback(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        for handle in [
            self.new_thread_button_focus(),
            &self.settings_ui.sidebar_focus,
            &self.sidebar_toggle_focus,
        ] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    fn focus_work_panel_fallback(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(tab) = self
            .work_panel
            .tab_focuses
            .values()
            .find(|pair| pair.tab.is_rendered(window))
        {
            window.focus(&tab.tab, cx);
            return true;
        }
        for handle in [&self.work_panel.panel_focus, &self.work_panel.toggle_focus] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    fn focus_top_bar_fallback(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        for handle in [
            &self.sidebar_toggle_focus,
            &self.minimize_focus,
            &self.maximize_focus,
            &self.close_focus,
        ] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    fn step_sidebar_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.frame.view().sidebar == SidebarMode::Nothing {
            return false;
        }
        let Some(focused) = window.focused(cx) else {
            return false;
        };
        let row_count = self.sidebar_interactive_count();
        if row_count == 0 {
            return false;
        }
        let target_index = if !backwards && focused == *self.new_thread_button_focus() {
            Some(0)
        } else if backwards && focused == self.settings_ui.sidebar_focus {
            row_count.checked_sub(1)
        } else if let Some((index, _)) = self.sidebar_row_position(&focused) {
            if backwards {
                index.checked_sub(1)
            } else if index + 1 < row_count {
                Some(index + 1)
            } else {
                None
            }
        } else {
            None
        };
        let Some(entry) = target_index.and_then(|idx| self.sidebar_entry_at(idx)) else {
            return false;
        };
        self.focus_sidebar_row_and_mark(&entry, window, cx)
    }

    fn redirect_sidebar_entry_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(focused) = window.focused(cx) else {
            return false;
        };
        if self.sidebar_row_position(&focused).is_none() {
            return false;
        }
        let row_count = self.sidebar_interactive_count();
        let target_index = if backwards {
            row_count.checked_sub(1)
        } else if row_count > 0 {
            Some(0)
        } else {
            None
        };
        let Some(entry) = target_index.and_then(|idx| self.sidebar_entry_at(idx)) else {
            return false;
        };
        self.focus_sidebar_row_and_mark(&entry, window, cx)
    }

    fn scroll_focused_sidebar_row_into_view(&self, window: &Window, cx: &Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        if let Some((_, list_index)) = self.sidebar_row_position(&focused) {
            self.thread_list
                .scroll_handle
                .scroll_to_item(list_index, ScrollStrategy::Nearest);
        }
    }

    fn sidebar_draft_count(&self) -> usize {
        self.thread_list.drafts.row_keys().count()
    }

    fn sidebar_interactive_count(&self) -> usize {
        self.sidebar_draft_count() + self.thread_list.rows.len()
    }

    fn sidebar_list_index_at(&self, index: usize) -> Option<usize> {
        let draft_count = self.sidebar_draft_count();
        if index < draft_count {
            return Some(index);
        }
        let thread_index = index - draft_count;
        if thread_index >= self.thread_list.rows.len() {
            return None;
        }
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        Some(draft_count + separator + thread_index)
    }

    fn sidebar_entry_at(&self, index: usize) -> Option<SidebarRowEntry> {
        let mut draft_count = 0usize;
        for (draft_index, row_key) in self.thread_list.drafts.row_keys().enumerate() {
            if draft_index == index {
                return Some(SidebarRowEntry {
                    row_key,
                    list_index: draft_index,
                });
            }
            draft_count += 1;
        }
        let thread_index = index.checked_sub(draft_count)?;
        let row = self.thread_list.rows.get(thread_index)?;
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        Some(SidebarRowEntry {
            row_key: thread_row_id(&row.thread_id),
            list_index: draft_count + separator + thread_index,
        })
    }

    fn sidebar_entry_for_list_index(&self, list_index: usize) -> Option<SidebarRowEntry> {
        let mut draft_count = 0usize;
        for (draft_index, row_key) in self.thread_list.drafts.row_keys().enumerate() {
            if draft_index == list_index {
                return Some(SidebarRowEntry {
                    row_key,
                    list_index,
                });
            }
            draft_count += 1;
        }
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        let thread_offset = draft_count + separator;
        let thread_index = list_index.checked_sub(thread_offset)?;
        let row = self.thread_list.rows.get(thread_index)?;
        Some(SidebarRowEntry {
            row_key: thread_row_id(&row.thread_id),
            list_index,
        })
    }

    fn sidebar_visible_interactive_list_indices(&self, visible: &Range<usize>) -> Vec<usize> {
        let draft_count = self.sidebar_draft_count();
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        let thread_offset = draft_count + separator;
        let thread_end = thread_offset + self.thread_list.rows.len();
        visible
            .clone()
            .filter(|&li| li < draft_count || (li >= thread_offset && li < thread_end))
            .collect()
    }

    fn sidebar_row_position(&self, handle: &FocusHandle) -> Option<(usize, usize)> {
        let (row_key, _) = self
            .thread_list
            .focus_handles
            .iter()
            .find(|(_, candidate)| *candidate == handle)?;
        let mut draft_count = 0usize;
        for (index, key) in self.thread_list.drafts.row_keys().enumerate() {
            draft_count += 1;
            if &key == row_key {
                return Some((index, index));
            }
        }
        let thread_id = row_key.strip_prefix("thread-row:")?;
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        let thread_index = self
            .thread_list
            .rows
            .iter()
            .position(|row| row.thread_id == thread_id)?;
        Some((
            draft_count + thread_index,
            draft_count + separator + thread_index,
        ))
    }
}
