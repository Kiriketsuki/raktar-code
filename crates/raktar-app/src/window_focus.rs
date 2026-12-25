//! Main window Tab stepping, overlay/modal Tab traps, sidebar scroll-into-view and B73 recovery.

use gpui::{App, Context, FocusHandle, KeyDownEvent, Window};

use crate::control_look::{
    cycle_focus_handles, handle_window_tab, is_plain_tab_key, record_keyboard_focus_step,
    record_recovery_fallback_handle, sync_focus_origin,
};
use crate::control_look_rule::{
    FocusArea, RecoveryAvailability, RecoveryTarget, focus_recovery_target,
};
use crate::main_window::MainWindow;
use crate::text_field::text_field_composition_open;
use crate::work_panel_model::WorkPanelPlacement;
use crate::work_panel_view::WORK_PANEL_OVERLAY_ID;

impl MainWindow {
    pub(crate) fn record_current_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        if self.last_focused_handle.as_ref() == Some(&focused) {
            return;
        }
        if !focused.is_rendered(window) {
            return;
        }
        self.check_scrolled_out_rename_focus(&focused, window, cx);
        self.last_focus_area = self.classify_focus_area(&focused, window, cx);
        self.last_focused_handle = Some(focused);
    }

    pub(crate) fn on_root_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handle_keyboard_bindings_recording_key(event, window, cx) {
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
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
        let was_in_sidebar_row = window.focused(cx).is_some_and(|handle| {
            self.sidebar_row_position(&handle).is_some()
                || self.sidebar_discard_row_position(&handle).is_some()
        });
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
        let reset_dialog_open = self.settings_reset.is_dialog_open(cx);
        let settings_dialog_open = reset_dialog_open
            || (settings_open
                && self
                    .settings_ui
                    .screen
                    .read_with(cx, |screen, cx| screen.dialog_is_open(cx)));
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

    fn cycle_dialog_tab_stops(
        mut stops: Vec<FocusHandle>,
        container: FocusHandle,
        notice_stops: Vec<FocusHandle>,
        backwards: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        stops.extend(notice_stops);
        if stops.is_empty() {
            window.focus(&container, cx);
            record_keyboard_focus_step(window, cx);
        } else {
            let _ = cycle_focus_handles(&stops, backwards, window, cx);
        }
    }

    fn handle_settings_screen_tab(
        &self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let notice_stops = self.notice_layer.tab_stops(cx);
        let screen = self.settings_ui.screen.clone();
        screen.update(cx, |screen, cx| {
            if screen.dialog_is_open(cx) {
                let (stops, container) = screen.dialog_tab_stops(cx);
                Self::cycle_dialog_tab_stops(stops, container, notice_stops, backwards, window, cx);
                true
            } else {
                screen.cycle_tab_with_extra(backwards, &notice_stops, window, cx)
            }
        })
    }

    fn handle_top_open_part_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings_reset.is_dialog_open(cx) {
            let notice_stops = self.notice_layer.tab_stops(cx);
            let (stops, container) = self.settings_reset.dialog_tab_stops(cx);
            Self::cycle_dialog_tab_stops(stops, container, notice_stops, backwards, window, cx);
            return true;
        }
        if self.handle_thread_action_tab(backwards, window, cx) {
            return true;
        }
        if self.settings_ui.screen.read(cx).is_open() {
            return self.handle_settings_screen_tab(backwards, window, cx);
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

    fn classify_focus_area(
        &self,
        focused: &FocusHandle,
        window: &Window,
        cx: &Context<Self>,
    ) -> FocusArea {
        if self.settings_reset.is_dialog_open(cx) {
            return FocusArea::SettingsDialog;
        }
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
        if focused == self.discard_undo_focus_handle() {
            return FocusArea::SidebarFooterControl;
        }
        if focused == self.new_thread_button_focus() || focused == &self.settings_ui.sidebar_focus {
            return FocusArea::SidebarControl;
        }
        if focused == &self.work_panel.toggle_focus
            || self.work_panel.panel_focus.contains_focused(window, cx)
        {
            return FocusArea::WorkPanel;
        }
        if let Some((index, list_index)) = self
            .sidebar_row_position(focused)
            .or_else(|| self.sidebar_discard_row_position(focused))
        {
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
            || focused == &self.composer.agent_notice.copy_focus
            || focused == &self.composer.agent_notice.text_focus
            || focused == &self.run_failure.close_focus
            || focused == &self.run_failure.copy_focus
            || focused == &self.run_failure.text_focus
            || focused == &self.notice_copy_focus
            || focused == &self.queue.notice.close_focus
            || focused == &self.queue.notice.copy_focus
            || focused == &self.queue.notice.text_focus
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
            RecoveryTarget::SidebarFooterFallback => self.focus_sidebar_footer_fallback(window, cx),
            RecoveryTarget::WorkPanelFallback => self.focus_work_panel_fallback(window, cx),
            RecoveryTarget::TopBarFallback => self.focus_top_bar_fallback(window, cx),
            RecoveryTarget::SettingsDialogFallback => {
                if self.settings_reset.focus_dialog_fallback(window, cx) {
                    return true;
                }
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
}
