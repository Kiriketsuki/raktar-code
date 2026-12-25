//! Unified shortcut dispatch and unreadable binding notice wiring of spec 15.

use gpui::{Context, KeyDownEvent, Window};
use raktar_client::ConnectionState;

use crate::app_lifecycle::{fatal_shown, with_drafts};
use crate::binding_condition::BindingConditionContext;
use crate::binding_dispatch::{
    KeyModifiers, ShortcutAction, binding_for_key_event, effective_binding_rules,
};
use crate::composer_model::TextCheck;
use crate::control_look::is_registered_button_focus;
use crate::environment_data::EnvironmentViewData;
use crate::key_routing::{
    KeyActor, KeyPressInfo, KeyRouteDecision, KeyRouteInput, route_key_press,
};
use crate::main_window::MainWindow;
use crate::new_thread::{NewThread, new_thread_allowed, new_thread_project_id};
use crate::route_view::Route;
use crate::shortcuts::Platform;
use crate::sidebar_view::ToggleSidebar;

impl MainWindow {
    pub(crate) fn route_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let recording = self.is_keyboard_bindings_recording(cx);
        let composition_open = crate::text_field::text_field_composition_open(window, cx);
        let actor = self.classify_key_actor(window, cx);
        let open_part_handles_escape = self.open_parts.read(cx).top().is_some();
        let modifiers = key_modifiers_from_event(event);
        let platform = Platform::current();
        let matched = self.match_shortcut_action(event, modifiers, platform, window, cx);
        let shortcut_allowed =
            matched.is_some_and(|action| self.shortcut_action_allowed(action, event.is_held, cx));
        let decision = route_key_press(KeyRouteInput {
            recording,
            composition_open,
            actor,
            open_part_handles_escape,
            key: KeyPressInfo {
                key: &event.keystroke.key,
                modifiers,
                prefer_character_input: event.prefer_character_input,
                is_held: event.is_held,
                platform,
            },
            matched_shortcut: matched,
            shortcut_allowed,
        });
        self.apply_key_route_decision(decision, event, window, cx)
    }

    fn apply_key_route_decision(
        &mut self,
        decision: KeyRouteDecision,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match decision {
            KeyRouteDecision::Record => {
                let _ = self.handle_keyboard_bindings_recording_key(event, window, cx);
                window.prevent_default();
                cx.stop_propagation();
                true
            }
            KeyRouteDecision::RunShortcut(action) => {
                self.execute_shortcut_action(action, event.is_held, window, cx);
                window.prevent_default();
                cx.stop_propagation();
                true
            }
            KeyRouteDecision::PassToControl => false,
        }
    }

    fn match_shortcut_action(
        &self,
        event: &KeyDownEvent,
        modifiers: KeyModifiers,
        platform: Platform,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<ShortcutAction> {
        let rules = effective_binding_rules(self.environment.keyboard_bindings());
        let context = self.binding_condition_context(window, cx);
        let rule =
            binding_for_key_event(&rules, &event.keystroke.key, modifiers, platform, &context)?;
        ShortcutAction::from_name(&rule.action)
    }

    pub(crate) fn sidebar_toggle_allowed(&self, cx: &Context<Self>) -> bool {
        if !self.app_shown || fatal_shown(cx) {
            return false;
        }
        let parts = self.open_parts.read(cx);
        if !parts.modal_is_open() {
            return true;
        }
        // Spec 15 B222 and A68: while Settings is the only modal in a wide window,
        // the sidebar shortcut still toggles the docked sidebar behind it.
        parts.only_settings_modal_is_open() && self.frame.is_wide()
    }

    fn shortcut_action_allowed(
        &self,
        action: ShortcutAction,
        is_held: bool,
        cx: &Context<Self>,
    ) -> bool {
        match action {
            ShortcutAction::SidebarShowHide => self.sidebar_toggle_allowed(cx),
            ShortcutAction::NewThread => self.new_thread_shortcut_allowed(cx),
            ShortcutAction::WorkPanelShowHide => {
                self.work_panel_shortcut_allowed(cx) && self.work_panel_has_project()
            }
            ShortcutAction::ClosePanelTab => self.work_panel_close_shortcut_allowed(cx),
            ShortcutAction::StopWork => self.stop_work_shortcut_allowed(is_held, cx),
        }
    }

    fn new_thread_shortcut_allowed(&self, cx: &Context<Self>) -> bool {
        let fatal = fatal_shown(cx);
        let modal_open = {
            let parts = self.open_parts.read(cx);
            let overlay_only = self.frame.overlay_open() && parts.len() == 1;
            !parts.is_empty() && !overlay_only
        };
        let has_project = with_drafts(cx, |drafts| {
            new_thread_project_id(self.view.route(), self.view.catalog(), drafts)
        })
        .flatten()
        .is_some();
        new_thread_allowed(self.app_shown, fatal, modal_open, has_project)
    }

    fn stop_work_shortcut_allowed(&self, is_held: bool, cx: &Context<Self>) -> bool {
        let open_parts_free =
            crate::open_parts_state::escape_is_free(&self.open_parts, is_held, cx);
        let settings_open = self.settings_screen().read_with(cx, |s, _| s.is_open());
        let work_can_stop = self
            .route_thread_id()
            .is_some_and(|id| self.stop.model.has_stoppable_work(&id));
        let connected = self.state.connection.state == ConnectionState::Connected;
        open_parts_free && !settings_open && work_can_stop && connected
    }

    fn execute_shortcut_action(
        &mut self,
        action: ShortcutAction,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_held {
            return;
        }
        match action {
            ShortcutAction::SidebarShowHide => {
                self.on_toggle_sidebar_action(&ToggleSidebar, window, cx);
            }
            ShortcutAction::NewThread => self.on_new_thread_action(&NewThread, window, cx),
            ShortcutAction::WorkPanelShowHide => self.toggle_work_panel(window, cx),
            ShortcutAction::ClosePanelTab => self.close_active_work_panel_tab(window, cx),
            ShortcutAction::StopWork => self.press_stop_current(cx),
        }
    }

    fn classify_key_actor(&self, window: &Window, cx: &Context<Self>) -> KeyActor {
        if self
            .composer
            .popup
            .as_ref()
            .is_some_and(|p| p.read(cx).is_open())
        {
            return KeyActor::Chooser;
        }
        if self.row_menu.is_open() {
            return KeyActor::RowMenu;
        }
        let settings_open = self.settings_ui.screen.read(cx).is_open();
        let settings_dialog = self.settings_ui.screen.read(cx).dialog_is_open(cx);
        let other_modal = self.open_parts.read(cx).modal_is_open()
            && !self.open_parts.read(cx).only_settings_modal_is_open();
        if settings_dialog || other_modal {
            return KeyActor::Dialog;
        }
        if crate::text_field::any_text_field_focused(window, cx) {
            if self.thread_rename.is_open() {
                return KeyActor::RenameField;
            }
            return if settings_open {
                KeyActor::ProviderField
            } else {
                KeyActor::Composer
            };
        }
        if self.notice_copy_focus.is_focused(window)
            || self
                .timeline
                .read_with(cx, |timeline, cx| timeline.has_text_selection(cx))
        {
            return KeyActor::CopyableText;
        }
        if let Some(focused) = window.focused(cx)
            && (is_registered_button_focus(&focused, window, cx) || focused.tab_stop)
        {
            return KeyActor::FocusedButton;
        }
        if settings_open {
            KeyActor::OpenSettings
        } else {
            KeyActor::MainWindow
        }
    }

    pub(crate) fn binding_condition_context(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> BindingConditionContext {
        let preview_focused = self.work_panel_has_focus(window);
        let composer_focused = self.drafts.composer.as_ref().is_some_and(|composer| {
            composer.read_with(cx, |composer, cx| {
                composer.focus_handle(cx).is_focused(window)
            })
        });
        let other_text_field = crate::text_field::non_composer_text_field_focused(window, cx);
        let text_check = match self.view.route() {
            Route::Thread { .. } => self.composer.text_check,
            Route::Home | Route::Draft { .. } | Route::Unknown => self.drafts.text_check,
        };
        BindingConditionContext {
            // Slice 1 has no terminal pane yet, so terminal focus is always false.
            terminal_focused: false,
            preview_focused,
            editable_field_focused: composer_focused || other_text_field,
            empty_composer_focused: composer_focused && text_check == TextCheck::Empty,
        }
    }

    pub(crate) fn observe_binding_problem_notice(&mut self, cx: &mut Context<Self>) {
        let EnvironmentViewData::Live(parts) = &self.environment else {
            return;
        };
        if let Some(notice) = self
            .binding_problem_notice
            .observe_live(&parts.keyboard_bindings.problems)
        {
            self.push_notice(notice, cx);
        }
    }
}

fn key_modifiers_from_event(event: &KeyDownEvent) -> KeyModifiers {
    let modifiers = event.keystroke.modifiers;
    KeyModifiers {
        control: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
        platform: modifiers.platform,
        function: modifiers.function,
    }
}
