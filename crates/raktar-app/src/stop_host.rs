//! Main window wiring of the stop state machine, its timer and its notices.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, FocusHandle, KeyDownEvent, Task, Window};
use raktar_client::{
    ClientError, ConnectionState, EmergencyStopInput, EmergencyStopReply, StopThreadInput,
    StopThreadReply,
};

use crate::app_lifecycle::{has_shell, start_emergency_stop, start_stop_thread};
use crate::client_ids::{new_command_id, random_id_source};
use crate::composer_model::TextCheck;
use crate::control_look::control_focus_handle;
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeKind};
use crate::route_view::Route;
use crate::shortcuts::Platform;
use crate::stop_model::{
    ComposerButton, PresentedRun, StopClock, StopEvent, StopInput, StopLine, StopModel, StopNotice,
    StopOutput, emergency_reply_outcome, presented_run_from_projection, stop_reply_outcome,
};
use crate::stop_shortcut::{
    StopFocusPlace, StopKeyEvent, StopModifiers, StopShortcutDecision, stop_shortcut_decision,
    stop_work_chords,
};
use crate::stop_texts;

const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";

pub trait StopCall: Send + Sync + 'static {
    fn start_stop(&self, command_id: String, input: StopThreadInput);
    fn start_emergency_stop(&self, command_id: String, input: EmergencyStopInput);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopButtonInput {
    pub run_id: String,
    pub enabled: bool,
    pub disabled_reason: Option<String>,
}

pub struct StopHost {
    pub(crate) model: StopModel,
    pub(crate) line: Option<StopLine>,
    pub(crate) timer: Option<Task<()>>,
    pub(crate) timer_generation: u64,
    pub(crate) timer_active: bool,
    pub(crate) stop_call: Option<Arc<dyn StopCall>>,
    pub(crate) clock_start: Instant,
    pub emergency_focus: FocusHandle,
}

impl StopHost {
    pub fn new(cx: &mut Context<MainWindow>) -> Self {
        Self {
            model: StopModel::new(),
            line: None,
            timer: None,
            timer_generation: 0,
            timer_active: false,
            stop_call: None,
            clock_start: cx.background_executor().now(),
            emergency_focus: control_focus_handle(cx),
        }
    }
}

impl MainWindow {
    pub fn set_stop_call(&mut self, call: Arc<dyn StopCall>) {
        self.stop.stop_call = Some(call);
    }

    pub fn stop_line(&self) -> Option<&StopLine> {
        self.stop.line.as_ref()
    }

    pub fn stop_timer_running(&self) -> bool {
        self.stop.timer_active
    }

    pub(crate) fn composer_stop_button(&self) -> Option<StopButtonInput> {
        if self.is_editing_queued_message() {
            return None;
        }
        let thread_id = match self.view.route() {
            Route::Thread { thread_id, .. } => thread_id,
            Route::Home | Route::Draft { .. } | Route::Unknown => return None,
        };
        let has_text = self.composer.text_check != TextCheck::Empty;
        match self.stop.model.composer_button(thread_id, has_text) {
            ComposerButton::Send => None,
            ComposerButton::Stop {
                run_id,
                enabled,
                disabled_reason,
                ..
            } => Some(StopButtonInput {
                run_id,
                enabled,
                disabled_reason,
            }),
        }
    }

    pub(crate) fn sync_stop_connection(&mut self, cx: &mut Context<Self>) {
        let state = self.state.connection.state;
        self.apply_stop_input(StopInput::Connection { state }, cx);
    }

    pub(crate) fn sync_stop_state_without_tail(&mut self, cx: &mut Context<Self>) {
        self.sync_stop_state_inner(false, cx);
    }

    fn sync_stop_state_inner(&mut self, update_tail: bool, cx: &mut Context<Self>) {
        let clock = stop_clock(cx, self.stop.clock_start);
        let active = self.route_thread_id();
        let had_line = self.stop.line.is_some();
        let mut outputs = Vec::new();
        if let Some(thread_id) = active.as_deref()
            && let Some(run) = self.presented_run_for(thread_id)
        {
            self.step_stop(
                StopInput::RunChanged {
                    thread_id: thread_id.to_string(),
                    run: Some(run),
                },
                clock,
                &mut outputs,
            );
        }
        let session_threads: Vec<String> = self
            .stop
            .model
            .session_threads()
            .into_iter()
            .map(str::to_string)
            .collect();
        for thread_id in session_threads {
            if active.as_deref() == Some(thread_id.as_str()) {
                continue;
            }
            if let Some(run) = self.presented_run_from_catalog(&thread_id) {
                self.step_stop(
                    StopInput::RunChanged {
                        thread_id,
                        run: Some(run),
                    },
                    clock,
                    &mut outputs,
                );
            }
        }
        self.apply_stop_outputs(outputs, cx);
        self.sync_stop_render_inner(update_tail, cx);
        let has_line = self.stop.line.is_some();
        if had_line != has_line || self.stop.timer_active != has_line {
            self.reschedule_stop_timer(cx);
        }
    }

    pub(crate) fn apply_stop_reply(
        &mut self,
        command_id: String,
        result: Result<StopThreadReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let outcome = stop_reply_outcome(result, connected);
        self.apply_stop_input(
            StopInput::StopReply {
                command_id,
                outcome,
            },
            cx,
        );
        true
    }

    pub(crate) fn apply_emergency_reply(
        &mut self,
        command_id: String,
        input: EmergencyStopInput,
        result: Result<EmergencyStopReply, ClientError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let connected = self.state.connection.state == ConnectionState::Connected;
        let outcome = emergency_reply_outcome(result, connected);
        self.apply_stop_input(
            StopInput::EmergencyReply {
                thread_id: input.thread_id,
                run_id: input.run_id.unwrap_or_default(),
                command_id,
                outcome,
            },
            cx,
        );
        true
    }

    pub(crate) fn handle_stop_click(
        &mut self,
        run_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread_id) = self.route_thread_id() else {
            return;
        };
        self.press_stop(thread_id, run_id, cx);
        if let Some(composer) = self.drafts.composer.clone() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            window.focus(&handle, cx);
        }
    }

    pub(crate) fn handle_emergency_stop_click(&mut self, run_id: String, cx: &mut Context<Self>) {
        let Some(thread_id) = self.route_thread_id() else {
            return;
        };
        let Some(command_id) = self.new_stop_command_id(cx) else {
            return;
        };
        self.apply_stop_input(
            StopInput::EmergencyPress {
                thread_id,
                run_id,
                command_id,
            },
            cx,
        );
    }

    pub(crate) fn handle_stop_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let bindings = self.environment.keyboard_bindings();
        let chords = stop_work_chords(bindings);
        let key_event = self.stop_key_event(event, window, cx);
        if stop_shortcut_decision(&chords, &key_event, Platform::current())
            != StopShortcutDecision::Stop
        {
            return false;
        }
        self.press_stop_current(cx);
        true
    }

    fn stop_key_event(
        &self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &Context<Self>,
    ) -> StopKeyEvent {
        let composing = self.drafts.composer.as_ref().is_some_and(|composer| {
            composer.read_with(cx, |composer, cx| composer.is_composing(cx))
        });
        let modifiers = event.keystroke.modifiers;
        let is_held = crate::held_key::key_event_is_held(event, window, cx);
        StopKeyEvent {
            key: event.keystroke.key.to_string(),
            modifiers: StopModifiers {
                control: modifiers.control,
                alt: modifiers.alt,
                shift: modifiers.shift,
                platform: modifiers.platform,
                function: modifiers.function,
            },
            repeat: is_held,
            composition_open: composing,
            open_parts_free: crate::open_parts_state::escape_is_free(&self.open_parts, is_held, cx),
            focus: self.stop_focus_place(window, cx),
            settings_screen_open: self
                .settings_screen()
                .read_with(cx, |screen, _| screen.is_open()),
            work_can_stop: self
                .route_thread_id()
                .is_some_and(|id| self.stop.model.has_stoppable_work(&id)),
            connected: self.state.connection.state == ConnectionState::Connected,
        }
    }

    fn stop_focus_place(&self, window: &Window, cx: &Context<Self>) -> StopFocusPlace {
        if self.work_panel_has_focus(window) {
            return StopFocusPlace::WorkPanel;
        }
        if crate::text_field::non_composer_text_field_focused(window, cx) {
            return StopFocusPlace::TextField;
        }
        if let Some(composer) = self.drafts.composer.clone() {
            let handle = composer.read_with(cx, |composer, cx| composer.focus_handle(cx));
            if handle.is_focused(window) {
                return if self.composer.text_check == TextCheck::Empty {
                    StopFocusPlace::EmptyComposer
                } else {
                    StopFocusPlace::ComposerWithText
                };
            }
        }
        StopFocusPlace::Other
    }

    pub fn press_stop_current(&mut self, cx: &mut Context<Self>) {
        let Some(thread_id) = self.route_thread_id() else {
            return;
        };
        let Some(run_id) = self
            .stop
            .model
            .presented_run_id(&thread_id)
            .map(str::to_string)
        else {
            return;
        };
        self.press_stop(thread_id, run_id, cx);
    }

    fn press_stop(&mut self, thread_id: String, run_id: String, cx: &mut Context<Self>) {
        let Some(command_id) = self.new_stop_command_id(cx) else {
            return;
        };
        self.apply_stop_input(
            StopInput::Press {
                thread_id,
                run_id,
                command_id,
            },
            cx,
        );
    }

    fn new_stop_command_id(&mut self, cx: &mut Context<Self>) -> Option<String> {
        match new_command_id(random_id_source) {
            Ok(id) => Some(id),
            Err(error) => {
                self.push_stop_failure_notice(error.message(), cx);
                None
            }
        }
    }

    fn apply_stop_input(&mut self, input: StopInput, cx: &mut Context<Self>) {
        let clock = stop_clock(cx, self.stop.clock_start);
        let (model, outputs) = self.stop.model.clone().step(StopEvent { at: clock, input });
        self.stop.model = model;
        self.apply_stop_outputs(outputs, cx);
        self.sync_stop_render(cx);
        self.reschedule_stop_timer(cx);
    }

    fn step_stop(&mut self, input: StopInput, clock: StopClock, outputs: &mut Vec<StopOutput>) {
        let (model, more) = self.stop.model.clone().step(StopEvent { at: clock, input });
        self.stop.model = model;
        outputs.extend(more);
    }

    fn apply_stop_outputs(&mut self, outputs: Vec<StopOutput>, cx: &mut Context<Self>) {
        for output in outputs {
            match output {
                StopOutput::SendStop {
                    thread_id,
                    command_id,
                } => {
                    self.on_run_stopped_for_approvals(&thread_id, cx);
                    let input = StopThreadInput { thread_id };
                    self.start_stop_command(command_id, input, cx);
                }
                StopOutput::SendEmergencyStop {
                    thread_id,
                    run_id,
                    command_id,
                } => {
                    self.on_run_stopped_for_approvals(&thread_id, cx);
                    let input = EmergencyStopInput {
                        thread_id,
                        run_id: Some(run_id),
                    };
                    self.start_emergency_command(command_id, input, cx);
                }
                StopOutput::Notice(notice) => self.push_stop_notice(notice, cx),
                StopOutput::AnnounceUnanswered { .. } => {
                    // The line label changes once on the same state transition.
                }
            }
        }
    }

    fn start_stop_command(
        &mut self,
        command_id: String,
        input: StopThreadInput,
        cx: &mut Context<Self>,
    ) {
        let started = if has_shell(cx) {
            start_stop_thread(cx, command_id.clone(), input)
        } else if let Some(call) = self.stop.stop_call.clone() {
            call.start_stop(command_id.clone(), input);
            true
        } else {
            false
        };
        if !started {
            self.apply_stop_reply(
                command_id,
                Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                cx,
            );
        }
    }

    fn start_emergency_command(
        &mut self,
        command_id: String,
        input: EmergencyStopInput,
        cx: &mut Context<Self>,
    ) {
        let started = if has_shell(cx) {
            start_emergency_stop(cx, command_id.clone(), input.clone())
        } else if let Some(call) = self.stop.stop_call.clone() {
            call.start_emergency_stop(command_id.clone(), input.clone());
            true
        } else {
            false
        };
        if !started {
            self.apply_emergency_reply(
                command_id,
                input,
                Err(ClientError::runtime(SHELL_UNAVAILABLE_MESSAGE)),
                cx,
            );
        }
    }

    fn push_stop_notice(&mut self, notice: StopNotice, cx: &mut Context<Self>) {
        self.push_notice(stop_notice_to_notice(notice), cx);
    }

    fn push_stop_failure_notice(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.push_notice(stop_failure_notice(reason), cx);
    }

    fn sync_stop_render(&mut self, cx: &mut Context<Self>) {
        self.sync_stop_render_inner(true, cx);
    }

    fn sync_stop_render_inner(&mut self, update_tail: bool, cx: &mut Context<Self>) {
        let had_line = self.stop.line.is_some();
        let active = self.route_thread_id();
        self.stop.line = active.as_deref().and_then(|id| self.stop.model.line(id));
        let has_line = self.stop.line.is_some();
        if update_tail && self.timeline_shows_queue() {
            self.sync_queue_tail_only(cx);
        } else if had_line != has_line {
            self.timeline
                .update(cx, |timeline, cx| timeline.on_viewport_changed(cx));
        }
        cx.notify();
    }

    fn reschedule_stop_timer(&mut self, cx: &mut Context<Self>) {
        self.stop.timer_generation = self.stop.timer_generation.wrapping_add(1);
        let generation = self.stop.timer_generation;
        let delay = self
            .route_thread_id()
            .and_then(|id| self.stop.model.next_tick_in(&id));
        let Some(mut delay) = delay else {
            self.stop.timer = None;
            self.stop.timer_active = false;
            return;
        };
        if delay.is_zero() {
            delay = Duration::from_millis(1);
        }
        self.stop.timer_active = true;
        self.stop.timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(delay).await;
                let next = this.update(cx, |view, cx| {
                    if view.stop.timer_generation != generation {
                        return None;
                    }
                    view.stop_tick(cx)
                });
                match next {
                    Ok(Some(next_delay)) if !next_delay.is_zero() => delay = next_delay,
                    Ok(Some(_)) => delay = Duration::from_millis(1),
                    _ => break,
                }
            }
        }));
    }

    fn stop_tick(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let clock = stop_clock(cx, self.stop.clock_start);
        let (model, outputs) = self.stop.model.clone().step(StopEvent {
            at: clock,
            input: StopInput::Tick,
        });
        self.stop.model = model;
        self.apply_stop_outputs(outputs, cx);
        self.sync_stop_render(cx);
        let next = self
            .route_thread_id()
            .and_then(|id| self.stop.model.next_tick_in(&id));
        if next.is_none() {
            self.stop.timer_active = false;
        }
        next
    }

    pub(crate) fn route_thread_id(&self) -> Option<String> {
        match self.view.route() {
            Route::Thread { thread_id, .. } => Some(thread_id.clone()),
            Route::Home | Route::Draft { .. } | Route::Unknown => None,
        }
    }

    fn presented_run_for(&self, thread_id: &str) -> Option<PresentedRun> {
        let row = self.view.catalog().thread(thread_id)?;
        let presented = row.presented_run.as_ref()?;
        let projection = self
            .view
            .thread()
            .filter(|thread| thread.thread_id == thread_id)
            .and_then(|thread| thread.content());
        Some(presented_run_from_projection(
            &presented.run_id,
            &presented.status,
            projection,
        ))
    }

    fn presented_run_from_catalog(&self, thread_id: &str) -> Option<PresentedRun> {
        let row = self.view.catalog().thread(thread_id)?;
        let presented = row.presented_run.as_ref()?;
        Some(presented_run_from_projection(
            &presented.run_id,
            &presented.status,
            None,
        ))
    }
}

pub(crate) fn stop_notice_to_notice(notice: StopNotice) -> Notice {
    let mut item = Notice::timed(notice.id, notice.kind, notice.text);
    if let Some(reason) = notice.reason {
        item = item.with_reason(reason);
    }
    item
}

pub(crate) fn stop_failure_notice(reason: &str) -> Notice {
    Notice::timed(
        stop_texts::STOP_FAILED_NOTICE_ID,
        NoticeKind::Error,
        stop_texts::stop_failed_notice_text(reason),
    )
    .with_reason(reason)
}

fn stop_clock(cx: &Context<MainWindow>, start: Instant) -> StopClock {
    StopClock {
        mono: cx
            .background_executor()
            .now()
            .saturating_duration_since(start),
        wall: crate::system_clock::current_timestamp(cx),
    }
}
