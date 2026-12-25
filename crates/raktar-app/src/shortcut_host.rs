//! Unified shortcut dispatch and unreadable binding notice wiring of spec 15.

use gpui::{Context, KeyDownEvent, Window};
use raktar_client::ConnectionState;

use crate::binding_condition::BindingConditionContext;
use crate::binding_dispatch::{
    KeyModifiers, ShortcutAction, binding_for_key_event, effective_binding_rules,
};
use crate::composer_model::TextCheck;
use crate::environment_data::EnvironmentViewData;
use crate::main_window::MainWindow;
use crate::new_thread::NewThread;
use crate::shortcuts::Platform;
use crate::sidebar_view::ToggleSidebar;

impl MainWindow {
    pub(crate) fn handle_app_shortcut_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if crate::text_field::text_field_composition_open(window, cx) {
            return false;
        }
        let rules = effective_binding_rules(self.environment.keyboard_bindings());
        let context = self.binding_condition_context(window, cx);
        let modifiers = key_modifiers_from_event(event);
        let Some(rule) = binding_for_key_event(
            &rules,
            &event.keystroke.key,
            modifiers,
            Platform::current(),
            &context,
        ) else {
            return false;
        };
        let Some(action) = ShortcutAction::from_name(&rule.action) else {
            return false;
        };
        self.dispatch_shortcut_action(action, event, window, cx)
    }

    fn dispatch_shortcut_action(
        &mut self,
        action: ShortcutAction,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            ShortcutAction::SidebarShowHide => {
                if !event.is_held {
                    self.on_toggle_sidebar_action(&ToggleSidebar, window, cx);
                }
                true
            }
            ShortcutAction::NewThread => {
                if !event.is_held {
                    self.on_new_thread_action(&NewThread, window, cx);
                }
                true
            }
            ShortcutAction::WorkPanelShowHide => {
                if !event.is_held && self.work_panel_shortcut_allowed(cx) {
                    self.toggle_work_panel(window, cx);
                }
                true
            }
            ShortcutAction::ClosePanelTab => {
                if !event.is_held && self.work_panel_close_shortcut_allowed(cx) {
                    self.close_active_work_panel_tab(window, cx);
                }
                true
            }
            ShortcutAction::StopWork => self.run_stop_shortcut_action(event, cx),
        }
    }

    fn run_stop_shortcut_action(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let open_parts_free =
            crate::open_parts_state::escape_is_free(&self.open_parts, event.is_held, cx);
        let settings_open = self
            .settings_screen()
            .read_with(cx, |screen, _| screen.is_open());
        let work_can_stop = self
            .route_thread_id()
            .is_some_and(|id| self.stop.model.has_stoppable_work(&id));
        let connected = self.state.connection.state == ConnectionState::Connected;
        let blocked =
            event.is_held || !open_parts_free || settings_open || !work_can_stop || !connected;
        if blocked {
            return false;
        }
        self.press_stop_current(cx);
        true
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
        BindingConditionContext {
            // Slice 1 has no terminal pane yet, so terminal focus is always false.
            terminal_focused: false,
            preview_focused,
            editable_field_focused: composer_focused || other_text_field,
            empty_composer_focused: composer_focused
                && self.composer.text_check == TextCheck::Empty,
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
