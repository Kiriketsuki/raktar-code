//! App runtime, quit, close and background poll duties of the desktop shell.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, App, AppContext, Global, Window};
use raktar_client::{
    AnswerApprovalRequestInput, CheckRequestInput, CreateProjectInput, CreateThreadInput,
    DeleteThreadInput, EditQueuedMessageInput, EmergencyStopInput, LocalAgentSettingsUpdate,
    RemoveQueuedMessageInput, RenameThreadInput, SendMessageInput, SetThreadPermissionModeInput,
    StopThreadInput, VisitThreadInput,
};

use crate::control_look::remove_window_focus_state;
use crate::environment_view::{AppliedShortcuts, default_shortcuts};
use crate::local_state::{Draft, LocalState, SavedThreadTexts};
use crate::model_choice::LastModelChoice;
use crate::preferences::{DevicePreferences, DeviceSetting, PreferenceWriteOutcome};
use crate::saved_text::{SaveBeforeSendError, SendSave};
use crate::shell_runner::{ShellEvent, ShellHandle};
use crate::state_writer::{PreferenceReadOutcome, StateWriteRunner};
use crate::storage::{FileStateStore, LocalStateStore, PREFERENCES_FILE, app_data_dir};
use crate::welcome_gate_model::LocalSettingsState;
use crate::window_frame::window_bounds_state;
use crate::window_placement::{Placement, PlacementTracker, Rect, WindowBoundsKind};

/// App state that outlives the main window. The runtime stops the server on quit.
pub struct AppRuntime {
    shell: Option<ShellHandle>,
    main_window: Option<AnyWindowHandle>,
    placement: PlacementTracker,
    store: Option<FileStateStore>,
    started: Instant,
    fatal_shown: bool,
    state_writer: StateWriteRunner,
    local_settings: LocalSettingsState,
    local_settings_path: Option<PathBuf>,
    shortcut_bindings: AppliedShortcuts,
    last_environment_identity: Option<String>,
    window_replacement_pending: bool,
}

impl Global for AppRuntime {}

impl AppRuntime {
    pub fn new(
        shell: Option<ShellHandle>,
        placement: PlacementTracker,
        store: Option<FileStateStore>,
        started: Instant,
    ) -> Self {
        let local_settings = match store.as_ref() {
            Some(store) => match FileStateStore::read_preferences_checked(store) {
                Ok(_) => LocalSettingsState::Ready,
                Err(_) => LocalSettingsState::Failed,
            },
            None => LocalSettingsState::Ready,
        };
        let mut state_writer = match store.as_ref() {
            Some(store) => StateWriteRunner::new(store.load_state(), store.clone()),
            None => StateWriteRunner::memory_only(LocalState::default()),
        };
        state_writer.set_preferences_writable(local_settings == LocalSettingsState::Ready);
        let local_settings_path = store.as_ref().map(FileStateStore::preferences_path);
        Self {
            shell,
            main_window: None,
            placement,
            store,
            started,
            fatal_shown: false,
            state_writer,
            local_settings,
            local_settings_path,
            shortcut_bindings: default_shortcuts(),
            last_environment_identity: None,
            window_replacement_pending: false,
        }
    }
}

pub(crate) fn window_replacement_pending(cx: &App) -> bool {
    cx.try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.window_replacement_pending)
}

pub(crate) fn set_window_replacement_pending(cx: &mut App, pending: bool) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    cx.global_mut::<AppRuntime>().window_replacement_pending = pending;
}

pub(crate) fn last_environment_identity(cx: &App) -> Option<String> {
    cx.try_global::<AppRuntime>()
        .and_then(|runtime| runtime.last_environment_identity.clone())
}

pub(crate) fn set_last_environment_identity(cx: &mut App, identity: String) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    cx.global_mut::<AppRuntime>().last_environment_identity = Some(identity);
}

pub(crate) fn initial_local_settings(cx: &App) -> LocalSettingsState {
    cx.try_global::<AppRuntime>()
        .map_or(LocalSettingsState::Reading, |runtime| {
            runtime.local_settings
        })
}

pub(crate) fn local_settings_path(cx: &App) -> String {
    if let Some(path) = cx
        .try_global::<AppRuntime>()
        .and_then(|runtime| runtime.local_settings_path.as_ref())
    {
        return path.to_string_lossy().into_owned();
    }
    app_data_dir()
        .map(|root| root.join(PREFERENCES_FILE).to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn request_local_settings_read(cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    runtime.local_settings = LocalSettingsState::Reading;
    runtime.state_writer.request_preferences_read();
}

pub(crate) fn take_local_settings_reads(cx: &mut App) -> Vec<PreferenceReadOutcome> {
    if !cx.has_global::<AppRuntime>() {
        return Vec::new();
    }
    let runtime = cx.global_mut::<AppRuntime>();
    let outcomes = runtime.state_writer.take_preference_read_outcomes();
    if let Some(last) = outcomes.last() {
        runtime.local_settings = if last.is_ok() {
            LocalSettingsState::Ready
        } else {
            LocalSettingsState::Failed
        };
    }
    outcomes
}

pub(crate) fn fatal_shown(cx: &App) -> bool {
    cx.try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.fatal_shown)
}

pub(crate) fn claim_fatal_error(cx: &mut App) -> bool {
    if !cx.has_global::<AppRuntime>() {
        return true;
    }
    let runtime = cx.global_mut::<AppRuntime>();
    if runtime.fatal_shown {
        return false;
    }
    runtime.fatal_shown = true;
    true
}

pub(crate) fn current_placement(cx: &App) -> Option<Placement> {
    cx.try_global::<AppRuntime>()
        .map(|runtime| runtime.placement.placement())
}

pub(crate) fn set_main_window_handle(cx: &mut App, handle: Option<AnyWindowHandle>) {
    if cx.has_global::<AppRuntime>() {
        cx.global_mut::<AppRuntime>().main_window = handle;
    }
}

pub(crate) fn set_pending_initial_maximize(cx: &mut App, pending: bool) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let now = runtime_now(&*cx);
    cx.global_mut::<AppRuntime>()
        .placement
        .set_pending_initial_maximize(pending, now);
}

pub(crate) fn has_shell(cx: &App) -> bool {
    cx.try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.shell.is_some())
}

pub(crate) fn saved_sidebar_open(cx: &App) -> bool {
    cx.try_global::<AppRuntime>()
        .is_none_or(|runtime| runtime.state_writer.state().sidebar.is_sidebar_open())
}

pub(crate) fn snapshot_error(cx: &App) -> Option<String> {
    let runtime = cx.try_global::<AppRuntime>()?;
    if runtime.window_replacement_pending {
        return None;
    }
    let shell = runtime.shell.as_ref()?;
    shell
        .request_snapshot()
        .err()
        .map(|error| error.message().to_string())
}

pub(crate) fn drain_shell_events(cx: &App) -> Vec<ShellEvent> {
    cx.try_global::<AppRuntime>()
        .and_then(|runtime| runtime.shell.as_ref())
        .map_or_else(Vec::new, ShellHandle::drain_events)
}

pub(crate) fn retry_shell(cx: &App) -> Option<String> {
    let runtime = cx.try_global::<AppRuntime>()?;
    if runtime.window_replacement_pending {
        return None;
    }
    let shell = runtime.shell.as_ref()?;
    shell
        .request_retry()
        .err()
        .map(|error| error.message().to_string())
}

pub(crate) fn set_shell_thread(cx: &App, route: Option<String>) -> Option<String> {
    let runtime = cx.try_global::<AppRuntime>()?;
    if runtime.window_replacement_pending {
        return None;
    }
    let shell = runtime.shell.as_ref()?;
    shell
        .set_thread(route)
        .err()
        .map(|error| error.message().to_string())
}

pub(crate) fn start_project_create(
    cx: &App,
    command_id: String,
    input: CreateProjectInput,
) -> bool {
    with_shell(cx, |shell| shell.start_project_create(command_id, input))
}

pub(crate) fn start_file_content_read(
    cx: &App,
    read_id: u64,
    folder: String,
    file_path: String,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_file_content_read(read_id, folder, file_path)
    })
}

pub(crate) fn start_file_diff_read(
    cx: &App,
    read_id: u64,
    folder: String,
    file_path: String,
    previous_path: Option<String>,
    ignore_white_space: bool,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_file_diff_read(
            read_id,
            folder,
            file_path,
            previous_path,
            ignore_white_space,
        )
    })
}

pub(crate) fn start_history_page_read(
    cx: &App,
    request_id: u64,
    thread_id: String,
    token: String,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_history_page_read(request_id, thread_id, token)
    })
}

pub(crate) fn start_send_message(cx: &App, command_id: String, input: SendMessageInput) -> bool {
    with_shell(cx, |shell| shell.start_send_message(command_id, input))
}

pub(crate) fn start_set_thread_permission_mode(
    cx: &App,
    command_id: String,
    input: SetThreadPermissionModeInput,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_set_thread_permission_mode(command_id, input)
    })
}

pub(crate) fn start_edit_queued_message(
    cx: &App,
    command_id: String,
    attempt_id: u64,
    input: EditQueuedMessageInput,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_edit_queued_message(command_id, attempt_id, input)
    })
}

pub(crate) fn start_remove_queued_message(
    cx: &App,
    command_id: String,
    input: RemoveQueuedMessageInput,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_remove_queued_message(command_id, input)
    })
}

pub(crate) fn start_create_thread(cx: &App, command_id: String, input: CreateThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_create_thread(command_id, input))
}

pub(crate) fn with_shell(
    cx: &App,
    run: impl FnOnce(
        &crate::shell_runner::ShellHandle,
    ) -> Result<(), crate::shell_runner::ShellWorkerError>,
) -> bool {
    cx.try_global::<AppRuntime>()
        .filter(|runtime| !runtime.window_replacement_pending)
        .and_then(|runtime| runtime.shell.as_ref())
        .is_some_and(|shell| run(shell).is_ok())
}

pub(crate) fn start_thread_visit(cx: &App, command_id: String, input: VisitThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_thread_visit(command_id, input))
}

pub(crate) fn start_stop_thread(cx: &App, command_id: String, input: StopThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_stop_thread(command_id, input))
}

pub(crate) fn start_rename_thread(cx: &App, command_id: String, input: RenameThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_rename_thread(command_id, input))
}

pub(crate) fn start_delete_thread(cx: &App, command_id: String, input: DeleteThreadInput) -> bool {
    with_shell(cx, |shell| shell.start_delete_thread(command_id, input))
}

pub(crate) fn start_emergency_stop(
    cx: &App,
    command_id: String,
    input: EmergencyStopInput,
) -> bool {
    with_shell(cx, |shell| shell.start_emergency_stop(command_id, input))
}

pub(crate) fn link_draft_for_save(
    cx: &mut App,
    draft_id: &str,
    target: crate::local_state::PromotionTarget,
    message_id: &str,
) {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return;
    }
    cx.global_mut::<AppRuntime>()
        .state_writer
        .link_draft_now(draft_id, target, message_id);
}

pub(crate) fn start_thread_lookup(
    cx: &App,
    thread_id: String,
    first_message_id: Option<String>,
) -> bool {
    with_shell(cx, |shell| shell.lookup_thread(thread_id, first_message_id))
}

pub(crate) fn start_approval_answer(
    cx: &App,
    command_id: String,
    input: AnswerApprovalRequestInput,
) -> bool {
    with_shell(cx, |shell| shell.start_approval_answer(command_id, input))
}

pub(crate) fn start_local_agent_settings_update(
    cx: &App,
    command_id: String,
    input: LocalAgentSettingsUpdate,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_local_agent_settings_update(command_id, input)
    })
}

pub(crate) fn start_server_settings_reset(cx: &App, command_id: String) -> bool {
    with_shell(cx, |shell| shell.start_server_settings_reset(command_id))
}

pub(crate) fn request_check(cx: &App, command_id: String, input: CheckRequestInput) -> bool {
    with_shell(cx, |shell| shell.request_check(command_id, input))
}

pub(crate) fn save_before_send(cx: &mut App, message_id: String, save: SendSave) {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return;
    }
    cx.global_mut::<AppRuntime>()
        .state_writer
        .save_before_send_now(message_id, save);
}

pub(crate) fn take_save_outcomes(cx: &mut App) -> Vec<(String, Result<(), SaveBeforeSendError>)> {
    if !cx.has_global::<AppRuntime>() {
        return Vec::new();
    }
    cx.global_mut::<AppRuntime>()
        .state_writer
        .take_save_outcomes()
}

pub(crate) fn record_sent_copy(
    cx: &mut App,
    key: &crate::local_state::ThreadTextKey,
    message_id: &str,
    text: &str,
) {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return;
    }
    cx.global_mut::<AppRuntime>()
        .state_writer
        .record_sent_copy(key, message_id, text);
}

pub(crate) fn local_state(cx: &App) -> Option<LocalState> {
    cx.try_global::<AppRuntime>()
        .map(|runtime| runtime.state_writer.state().clone())
}

fn with_gated_writer(cx: &mut App, write: impl FnOnce(&mut StateWriteRunner, i64)) {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    write(&mut cx.global_mut::<AppRuntime>().state_writer, now_ms);
}

pub(crate) fn set_drafts(cx: &mut App, drafts: BTreeMap<String, Draft>) {
    with_gated_writer(cx, |writer, now_ms| writer.set_drafts(drafts, now_ms));
}

pub(crate) fn set_last_model_choice(cx: &mut App, choice: Option<LastModelChoice>) {
    with_gated_writer(cx, |writer, now_ms| {
        writer.set_last_model_choice(choice, now_ms);
    });
}

pub(crate) fn with_drafts<R>(
    cx: &App,
    read: impl FnOnce(&BTreeMap<String, Draft>) -> R,
) -> Option<R> {
    let runtime = cx.try_global::<AppRuntime>()?;
    Some(read(&runtime.state_writer.state().drafts))
}

pub(crate) fn with_sidebar_visits<R>(
    cx: &App,
    read: impl FnOnce(&BTreeMap<String, i64>) -> R,
) -> Option<R> {
    let runtime = cx.try_global::<AppRuntime>()?;
    Some(read(&runtime.state_writer.state().sidebar.last_visit_times))
}

pub(crate) fn set_draft_text(cx: &mut App, draft_id: &str, text: String) {
    with_gated_writer(cx, |writer, now_ms| {
        writer.set_draft_text(draft_id, text, now_ms);
    });
}

pub(crate) fn drafts_revision(cx: &App) -> u64 {
    cx.try_global::<AppRuntime>()
        .map_or(0, |runtime| runtime.state_writer.drafts_revision())
}

pub(crate) fn thread_texts_revision(cx: &App) -> u64 {
    cx.try_global::<AppRuntime>()
        .map_or(0, |runtime| runtime.state_writer.thread_texts_revision())
}

pub(crate) fn with_thread_texts<R>(
    cx: &App,
    read: impl FnOnce(&SavedThreadTexts) -> R,
) -> Option<R> {
    let runtime = cx.try_global::<AppRuntime>()?;
    Some(read(&runtime.state_writer.state().thread_texts))
}

pub(crate) fn set_thread_texts(cx: &mut App, thread_texts: SavedThreadTexts) {
    with_gated_writer(cx, |writer, now_ms| {
        writer.set_thread_texts(thread_texts, now_ms);
    });
}

pub(crate) fn set_thread_text(cx: &mut App, key: &crate::local_state::ThreadTextKey, text: String) {
    with_gated_writer(cx, |writer, now_ms| {
        writer.set_thread_text(key, text, now_ms);
    });
}

pub(crate) fn delete_thread_saved_texts(cx: &mut App, key: &crate::local_state::ThreadTextKey) {
    with_gated_writer(cx, |writer, now_ms| {
        writer.delete_thread_texts(key, now_ms);
    });
}

pub(crate) fn write_thread_texts_now(cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    cx.global_mut::<AppRuntime>()
        .state_writer
        .write_thread_texts_now(now_ms);
}

pub(crate) fn write_drafts_now(cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    cx.global_mut::<AppRuntime>()
        .state_writer
        .write_drafts_now(now_ms);
}

pub(crate) fn saved_text_recovery_needed(cx: &App) -> bool {
    cx.try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.state_writer.saved_recovery_needed())
}

pub(crate) fn thread_text_is_empty(cx: &App, key: &crate::local_state::ThreadTextKey) -> bool {
    cx.try_global::<AppRuntime>()
        .is_none_or(|runtime| runtime.state_writer.thread_text_is_empty(key))
}

pub(crate) fn saved_unsent_text(
    cx: &App,
    key: &crate::local_state::ThreadTextKey,
) -> Option<String> {
    let runtime = cx.try_global::<AppRuntime>()?;
    runtime
        .state_writer
        .state()
        .thread_texts
        .unsent_text(key)
        .map(str::to_string)
}

pub(crate) fn accept_saved_copy(
    cx: &mut App,
    key: &crate::local_state::ThreadTextKey,
    message_id: &str,
) {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    cx.global_mut::<AppRuntime>()
        .state_writer
        .accept_send_copy_now(key, message_id, now_ms);
}

pub(crate) fn dismiss_saved_copy(
    cx: &mut App,
    key: &crate::local_state::ThreadTextKey,
    message_id: &str,
) {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    cx.global_mut::<AppRuntime>()
        .state_writer
        .dismiss_send_copy_now(key, message_id, now_ms);
}

pub(crate) fn fail_saved_send(
    cx: &mut App,
    key: &crate::local_state::ThreadTextKey,
    message_id: &str,
) -> Option<crate::saved_text::SavedTextEffect> {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return None;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    cx.global_mut::<AppRuntime>()
        .state_writer
        .fail_send_now(key, message_id, now_ms)
}

pub(crate) fn shortcut_bindings(cx: &App) -> Option<AppliedShortcuts> {
    cx.try_global::<AppRuntime>()
        .map(|runtime| runtime.shortcut_bindings.clone())
}

pub(crate) fn set_shortcut_bindings(cx: &mut App, bindings: AppliedShortcuts) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    cx.global_mut::<AppRuntime>().shortcut_bindings = bindings;
}

pub(crate) fn bounds_changed(cx: &mut App, bounds: Rect, maximized: bool, now: Duration) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    cx.global_mut::<AppRuntime>()
        .placement
        .bounds_changed(bounds, maximized, now);
}

pub(crate) fn set_sidebar_open(cx: &mut App, open: bool) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    cx.global_mut::<AppRuntime>()
        .state_writer
        .set_sidebar_open(open, now_ms);
}

pub(crate) fn record_thread_visit(cx: &mut App, thread_id: &str, visited_at_ms: i64) {
    if !cx.has_global::<AppRuntime>() || window_replacement_pending(cx) {
        return;
    }
    let now_ms = duration_ms(runtime_now(&*cx));
    cx.global_mut::<AppRuntime>()
        .state_writer
        .set_thread_visit(thread_id, visited_at_ms, now_ms);
}

/// Register the quit flush and server stop at the synchronous part of App::on_app_quit.
pub fn install_quit_observer(cx: &mut App) {
    cx.on_app_quit(|cx| {
        shutdown_app(cx);
        async {}
    })
    .detach();
}

fn shutdown_app(cx: &mut App) {
    crate::x11_held_key::shutdown_x11_held_key(cx);
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let need_live = {
        let tracker = &cx.global::<AppRuntime>().placement;
        tracker.has_pending_save() && tracker.preserves_normal_bounds()
    };
    let live = live_bounds_if(cx, need_live);
    let runtime = cx.global_mut::<AppRuntime>();
    if let Some(shell) = runtime.shell.take()
        && shell.shutdown().is_err()
    {
        // Quit cannot report a failed worker join to the person.
    }
    let now = runtime.started.elapsed();
    if let Some(record) = runtime.placement.flush_on_quit_live(live, now) {
        save_placement_record(runtime, record, None);
    }
    let now_ms = duration_ms(now);
    runtime.state_writer.shutdown(now_ms);
}

pub(crate) fn poll_placement(now: Duration, cx: &mut App) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let need_live = {
        let tracker = &cx.global::<AppRuntime>().placement;
        if !tracker.is_save_due(now) {
            return;
        }
        tracker.preserves_normal_bounds()
    };
    let live = live_bounds_if(cx, need_live);
    let runtime = cx.global_mut::<AppRuntime>();
    let Some(record) = runtime.placement.take_due_record_live(now, live) else {
        return;
    };
    save_placement_record(runtime, record, Some(now));
}

pub(crate) fn poll_state_writer(now: Duration, cx: &mut App) -> Vec<PreferenceWriteOutcome> {
    if !cx.has_global::<AppRuntime>() {
        return Vec::new();
    }
    let now_ms = duration_ms(now);
    let runtime = cx.global_mut::<AppRuntime>();
    runtime.state_writer.poll(now_ms);
    runtime.state_writer.take_preference_outcomes()
}

pub(crate) fn take_local_state_write_failures(cx: &mut App) -> crate::local_state::DueWrites {
    if !cx.has_global::<AppRuntime>() {
        return crate::local_state::DueWrites::default();
    }
    cx.global_mut::<AppRuntime>()
        .state_writer
        .take_write_failure_notices()
}

pub(crate) fn latest_state_write_due_ms(cx: &App) -> Option<i64> {
    cx.try_global::<AppRuntime>()
        .and_then(|runtime| runtime.state_writer.latest_due_ms())
}

pub(crate) fn preference_writes_pending(cx: &App) -> bool {
    cx.try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.state_writer.has_pending_preferences())
}

pub(crate) fn state_writes_pending(cx: &App) -> bool {
    cx.try_global::<AppRuntime>()
        .is_some_and(|runtime| runtime.state_writer.has_pending_writes())
}

pub(crate) fn save_preferences_now(
    cx: &mut App,
    preferences: DevicePreferences,
    changed: DeviceSetting,
) {
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    cx.global_mut::<AppRuntime>()
        .state_writer
        .save_preferences_now(preferences, changed);
}

pub(crate) fn close_main_window_cleanup(window: &mut Window, cx: &mut App) {
    remove_window_focus_state(window.window_handle(), cx);
    if !cx.has_global::<AppRuntime>() {
        return;
    }
    let (bounds, kind) = window_bounds_state(window);
    let runtime = cx.global_mut::<AppRuntime>();
    runtime.main_window = None;
    let now = runtime.started.elapsed();
    let record = runtime.placement.close_record_live(bounds, kind, now);
    save_placement_record(runtime, record, Some(now));
    runtime.state_writer.flush_now(duration_ms(now));
}

pub(crate) fn duration_ms(now: Duration) -> i64 {
    i64::try_from(now.as_millis()).unwrap_or(i64::MAX)
}

pub(crate) fn runtime_now(cx: &impl AppContext) -> Duration {
    cx.read_global(|runtime: &AppRuntime, _| runtime.started.elapsed())
}

pub(crate) fn runtime_now_or_zero(cx: &App) -> Duration {
    cx.try_global::<AppRuntime>()
        .map_or(Duration::ZERO, |runtime| runtime.started.elapsed())
}

fn live_bounds_if(cx: &mut App, need: bool) -> Option<(Rect, WindowBoundsKind)> {
    let handle = need
        .then(|| cx.try_global::<AppRuntime>()?.main_window)
        .flatten()?;
    handle
        .update(cx, |_, window, _| window_bounds_state(window))
        .ok()
}

fn save_placement_record(runtime: &mut AppRuntime, record: Placement, retry_at: Option<Duration>) {
    let saved = runtime.placement.saved_record(record);
    let written = runtime
        .store
        .as_ref()
        .map_or(Ok(()), |store| store.save_saved_window_placement(&saved));
    if written.is_ok() {
        runtime.placement.mark_saved();
    } else if let Some(now) = retry_at {
        runtime.placement.retry_after_failure(now);
    }
}
