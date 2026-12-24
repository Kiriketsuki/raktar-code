//! Background writer for scheduled local state saves of spec 14 B25 to B29.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::local_state::{
    Draft, DueWrites, LocalState, SavedThreadTexts, SidebarState, ThreadTextKey, WriteSchedule,
    cancel_thread_text_write, flush_writes, link_draft_for_send, record_write_outcomes,
    reschedule_thread_text_now, schedule_draft_write, schedule_last_choice_write,
    schedule_sidebar_write, schedule_thread_text_write, set_draft_text as set_draft_text_in_state,
    take_due_writes,
};
use crate::model_choice::LastModelChoice;
use crate::preferences::{DevicePreferences, DeviceSetting, PreferenceWriteOutcome};
use crate::saved_text::{
    SaveBeforeSendError, SavedTextEffect, SendSave, accept_send_copy, delete_thread_texts,
    dismiss_send_copy, fail_send, record_send_copy, save_before_send, set_thread_text_owned,
};
use crate::storage::{LocalStateStore, StorageError, StorageErrorKind};

pub type PreferenceReadOutcome = Result<DevicePreferences, StorageError>;

const WRITER_THREAD_NAME: &str = "local-state-writer";
const FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
pub const WRITER_SHUTDOWN_LIMIT: Duration = Duration::from_secs(5);

type SharedStore = Arc<Mutex<Box<dyn LocalStateStore + Send>>>;

fn shared_store<S: LocalStateStore + Send + 'static>(store: S) -> SharedStore {
    let boxed: Box<dyn LocalStateStore + Send> = Box::new(store);
    Arc::new(Mutex::new(boxed))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct WriteTask {
    sidebar: Option<SidebarState>,
    drafts: Option<BTreeMap<String, Draft>>,
    thread_texts: Option<SavedThreadTexts>,
    last_choice: Option<Option<LastModelChoice>>,
}

enum WriteCommand {
    Write {
        task: WriteTask,
        reply: Option<Sender<(DueWrites, DueWrites)>>,
    },
    SaveBeforeSend {
        message_id: String,
        state: LocalState,
        save: SendSave,
    },
    Preferences {
        preferences: DevicePreferences,
        outcome: PreferenceWriteOutcome,
    },
    ReadPreferences,
    Stop,
}

struct PendingPreferenceWrite {
    preferences: DevicePreferences,
    outcome: PreferenceWriteOutcome,
}

#[derive(Default)]
struct PreferenceWrites {
    outcomes: Vec<PreferenceWriteOutcome>,
    inline: Vec<PendingPreferenceWrite>,
    pending: usize,
}

/// State plus the delayed, flushed and retried save runner of spec 14.
pub struct StateWriteRunner {
    state: LocalState,
    drafts_revision: u64,
    thread_texts_revision: u64,
    schedule: WriteSchedule,
    write_failure_notices: DueWrites,
    commands: Option<Sender<WriteCommand>>,
    outcomes: Receiver<(DueWrites, DueWrites)>,
    save_outcomes: Receiver<(String, Result<(), SaveBeforeSendError>)>,
    pending_save_outcomes: Vec<(String, Result<(), SaveBeforeSendError>)>,
    preference_outcomes: Receiver<PreferenceWriteOutcome>,
    preference_reads: Receiver<PreferenceReadOutcome>,
    pending_read_outcomes: Vec<PreferenceReadOutcome>,
    preferences_writable: bool,
    preferences: PreferenceWrites,
    saved_preferences: DevicePreferences,
    join: Option<JoinHandle<()>>,
    done: Option<Receiver<()>>,
    inline_store: Option<SharedStore>,
    memory_only: bool,
}

impl StateWriteRunner {
    pub fn new<S>(state: LocalState, store: S) -> Self
    where
        S: LocalStateStore + Send + 'static,
    {
        let saved_preferences = store.load_preferences();
        let store = shared_store(store);
        let (command_sender, command_receiver) = mpsc::channel();
        let (outcome_sender, outcomes) = mpsc::channel();
        let (save_sender, save_outcomes) = mpsc::channel();
        let (preference_sender, preference_outcomes) = mpsc::channel();
        let (preference_read_sender, preference_reads) = mpsc::channel();
        let (done_sender, done) = mpsc::channel();
        let thread_store = Arc::clone(&store);
        let spawned = thread::Builder::new()
            .name(WRITER_THREAD_NAME.to_string())
            .spawn(move || {
                run_writer(
                    thread_store,
                    command_receiver,
                    outcome_sender,
                    save_sender,
                    preference_sender,
                    preference_read_sender,
                );
                // A closed done receiver only means the runner let the thread go.
                let _ = done_sender.send(());
            });
        let (commands, join, done, inline_store) = match spawned {
            Ok(join) => (Some(command_sender), Some(join), Some(done), None),
            Err(_error) => (None, None, None, Some(store)),
        };
        Self {
            state,
            drafts_revision: 0,
            thread_texts_revision: 0,
            schedule: WriteSchedule::default(),
            write_failure_notices: DueWrites::default(),
            commands,
            outcomes,
            save_outcomes,
            pending_save_outcomes: Vec::new(),
            preference_outcomes,
            preference_reads,
            pending_read_outcomes: Vec::new(),
            preferences_writable: true,
            preferences: PreferenceWrites::default(),
            saved_preferences,
            join,
            done,
            inline_store,
            memory_only: false,
        }
    }

    pub fn memory_only(state: LocalState) -> Self {
        let (_command_sender, _command_receiver) = mpsc::channel::<WriteCommand>();
        let (_outcome_sender, outcomes) = mpsc::channel::<(DueWrites, DueWrites)>();
        let (_save_sender, save_outcomes) = mpsc::channel();
        let (_preference_sender, preference_outcomes) = mpsc::channel();
        let (_preference_read_sender, preference_reads) = mpsc::channel();
        Self {
            state,
            drafts_revision: 0,
            thread_texts_revision: 0,
            schedule: WriteSchedule::default(),
            write_failure_notices: DueWrites::default(),
            commands: None,
            outcomes,
            save_outcomes,
            pending_save_outcomes: Vec::new(),
            preference_outcomes,
            preference_reads,
            pending_read_outcomes: Vec::new(),
            preferences_writable: true,
            preferences: PreferenceWrites::default(),
            saved_preferences: DevicePreferences::default(),
            join: None,
            done: None,
            inline_store: None,
            memory_only: true,
        }
    }

    #[cfg(test)]
    fn with_inline_store<S>(state: LocalState, store: S) -> Self
    where
        S: LocalStateStore + Send + 'static,
    {
        let saved_preferences = store.load_preferences();
        let store = shared_store(store);
        let (_command_sender, _command_receiver) = mpsc::channel::<WriteCommand>();
        let (_outcome_sender, outcomes) = mpsc::channel::<(DueWrites, DueWrites)>();
        let (_save_sender, save_outcomes) = mpsc::channel();
        let (_preference_sender, preference_outcomes) = mpsc::channel();
        let (_preference_read_sender, preference_reads) = mpsc::channel();
        Self {
            state,
            drafts_revision: 0,
            thread_texts_revision: 0,
            schedule: WriteSchedule::default(),
            write_failure_notices: DueWrites::default(),
            commands: None,
            outcomes,
            save_outcomes,
            pending_save_outcomes: Vec::new(),
            preference_outcomes,
            preference_reads,
            pending_read_outcomes: Vec::new(),
            preferences_writable: true,
            preferences: PreferenceWrites::default(),
            saved_preferences,
            join: None,
            done: None,
            inline_store: Some(store),
            memory_only: false,
        }
    }

    pub fn state(&self) -> &LocalState {
        &self.state
    }

    pub fn drafts_revision(&self) -> u64 {
        self.drafts_revision
    }

    pub fn thread_texts_revision(&self) -> u64 {
        self.thread_texts_revision
    }

    pub fn has_pending_writes(&self) -> bool {
        self.schedule.has_pending()
    }

    pub fn latest_due_ms(&self) -> Option<i64> {
        self.schedule.max_due_at_ms()
    }

    pub fn take_write_failure_notices(&mut self) -> DueWrites {
        std::mem::take(&mut self.write_failure_notices)
    }

    pub fn has_pending_preferences(&self) -> bool {
        self.preferences.pending > 0
    }

    pub fn take_preference_outcomes(&mut self) -> Vec<PreferenceWriteOutcome> {
        std::mem::take(&mut self.preferences.outcomes)
    }

    pub fn set_preferences_writable(&mut self, writable: bool) {
        self.preferences_writable = writable;
    }

    pub fn request_preferences_read(&mut self) {
        if self.memory_only {
            self.record_read_outcome(Ok(DevicePreferences::default()));
            return;
        }
        if let Some(commands) = self.commands.as_ref()
            && commands.send(WriteCommand::ReadPreferences).is_ok()
        {
            return;
        }
        if let Some(store) = self.inline_store.clone() {
            let outcome = match store.lock() {
                Ok(guard) => guard.read_preferences_checked(),
                Err(_) => Err(StorageError::new(StorageErrorKind::Read)),
            };
            self.record_read_outcome(outcome);
            return;
        }
        self.record_read_outcome(Err(StorageError::new(StorageErrorKind::Read)));
    }

    pub fn take_preference_read_outcomes(&mut self) -> Vec<PreferenceReadOutcome> {
        self.drain_preference_reads();
        std::mem::take(&mut self.pending_read_outcomes)
    }

    pub fn set_sidebar(&mut self, sidebar: SidebarState, now_ms: i64) {
        self.state.sidebar = sidebar;
        self.schedule = schedule_sidebar_write(self.schedule, now_ms);
    }

    pub fn set_sidebar_open(&mut self, open: bool, now_ms: i64) {
        let sidebar = self.state.sidebar.clone().set_sidebar_open(open);
        self.set_sidebar(sidebar, now_ms);
    }

    pub fn set_thread_visit(&mut self, thread_id: &str, visited_at_ms: i64, now_ms: i64) {
        let sidebar = self
            .state
            .sidebar
            .clone()
            .record_thread_visit(thread_id, visited_at_ms);
        self.set_sidebar(sidebar, now_ms);
    }

    /// Change the drafts and raise their revision. Spec 09 B66.
    fn change_drafts(&mut self, change: impl FnOnce(LocalState) -> LocalState) {
        let state = std::mem::take(&mut self.state);
        self.state = change(state);
        self.drafts_revision = self.drafts_revision.wrapping_add(1);
    }

    pub fn set_drafts(&mut self, drafts: BTreeMap<String, Draft>, now_ms: i64) {
        self.change_drafts(|mut state| {
            state.drafts = drafts;
            state
        });
        self.schedule = schedule_draft_write(self.schedule, now_ms);
    }

    pub fn set_draft_text(&mut self, draft_id: &str, text: String, now_ms: i64) {
        // A composer key press changes only the open draft text. Its row keeps its snapshot text.
        let state = std::mem::take(&mut self.state);
        self.state = set_draft_text_in_state(state, draft_id, text);
        self.schedule = schedule_draft_write(self.schedule, now_ms);
    }

    /// Link a draft to its new thread before the save-before-send write.
    pub fn link_draft_now(
        &mut self,
        draft_id: &str,
        target: crate::local_state::PromotionTarget,
        message_id: &str,
    ) {
        self.change_drafts(|state| link_draft_for_send(state, draft_id, target, message_id));
    }

    pub fn set_thread_texts(&mut self, thread_texts: SavedThreadTexts, now_ms: i64) {
        self.state.thread_texts = thread_texts;
        self.thread_texts_revision = self.thread_texts_revision.wrapping_add(1);
        self.schedule = schedule_thread_text_write(self.schedule, now_ms);
    }

    pub fn set_last_model_choice(&mut self, choice: Option<LastModelChoice>, now_ms: i64) {
        self.state.last_model_choice = choice;
        self.schedule = schedule_last_choice_write(self.schedule, now_ms);
    }

    pub fn set_thread_text(&mut self, key: &ThreadTextKey, text: String, now_ms: i64) {
        let had = self
            .state
            .thread_texts
            .unsent_text(key)
            .is_some_and(crate::sidebar_discard_model::has_nonblank_text);
        let has = crate::sidebar_discard_model::has_nonblank_text(&text);
        let state = std::mem::take(&mut self.state);
        self.state = set_thread_text_owned(state, key, text);
        if had != has {
            self.thread_texts_revision = self.thread_texts_revision.wrapping_add(1);
        }
        self.schedule = schedule_thread_text_write(self.schedule, now_ms);
    }

    /// Delete all saved texts for a deleted thread under spec 14 B166.
    pub fn delete_thread_texts(&mut self, key: &ThreadTextKey, now_ms: i64) {
        let before = self.state.thread_texts.clone();
        let state = std::mem::take(&mut self.state);
        self.state = delete_thread_texts(state, key);
        if self.state.thread_texts != before {
            self.schedule = schedule_thread_text_write(self.schedule, now_ms);
        }
    }

    /// Ask the background writer to save thread texts right away without blocking.
    pub fn write_thread_texts_now(&mut self, now_ms: i64) {
        self.schedule = reschedule_thread_text_now(self.schedule);
        self.poll(now_ms);
    }

    pub fn thread_text_is_empty(&self, key: &ThreadTextKey) -> bool {
        self.state.thread_texts.unsent_text(key).is_none()
    }

    pub fn accept_send_copy_now(&mut self, key: &ThreadTextKey, message_id: &str, now_ms: i64) {
        let state = std::mem::take(&mut self.state);
        self.state = accept_send_copy(state, key, message_id);
        self.schedule = schedule_thread_text_write(self.schedule, now_ms);
    }

    pub fn dismiss_send_copy_now(&mut self, key: &ThreadTextKey, message_id: &str, now_ms: i64) {
        let state = std::mem::take(&mut self.state);
        self.state = dismiss_send_copy(state, key, message_id);
        self.schedule = schedule_thread_text_write(self.schedule, now_ms);
    }

    pub fn fail_send_now(
        &mut self,
        key: &ThreadTextKey,
        message_id: &str,
        now_ms: i64,
    ) -> Option<SavedTextEffect> {
        let state = std::mem::take(&mut self.state);
        let (next, effect) = fail_send(state, key, message_id);
        self.state = next;
        if matches!(effect, Some(SavedTextEffect::PutInComposer { .. })) {
            self.thread_texts_revision = self.thread_texts_revision.wrapping_add(1);
        }
        self.schedule = schedule_thread_text_write(self.schedule, now_ms);
        effect
    }

    pub fn saved_recovery_needed(&self) -> bool {
        let copy = self
            .state
            .thread_texts
            .environments
            .values()
            .flat_map(|threads| threads.values())
            .flat_map(|entries| entries.iter())
            .any(|entry| entry.message_id.is_some() && !entry.sent_this_run);
        let promoting = self
            .state
            .drafts
            .values()
            .any(|draft| draft.promotion_target.is_some() && !draft.promotion_started_this_run);
        copy || promoting
    }

    pub fn save_before_send_now(&mut self, message_id: String, save: SendSave) {
        let is_thread_save = matches!(save, SendSave::Thread { .. });
        let Some(commands) = self.commands.as_ref() else {
            self.pending_save_outcomes
                .push((message_id, Err(SaveBeforeSendError::WriterStopped)));
            return;
        };
        let command = WriteCommand::SaveBeforeSend {
            message_id: message_id.clone(),
            state: self.state.clone(),
            save,
        };
        if commands.send(command).is_err() {
            self.pending_save_outcomes
                .push((message_id, Err(SaveBeforeSendError::WriterStopped)));
        } else if is_thread_save {
            self.schedule = cancel_thread_text_write(self.schedule);
        }
    }

    pub fn take_save_outcomes(&mut self) -> Vec<(String, Result<(), SaveBeforeSendError>)> {
        while let Ok(outcome) = self.save_outcomes.try_recv() {
            self.pending_save_outcomes.push(outcome);
        }
        let outcomes = std::mem::take(&mut self.pending_save_outcomes);
        if outcomes.iter().any(|(_, result)| result.is_err()) {
            self.schedule = reschedule_thread_text_now(self.schedule);
        }
        outcomes
    }

    pub fn record_sent_copy(&mut self, key: &ThreadTextKey, message_id: &str, text: &str) {
        let had = self
            .state
            .thread_texts
            .unsent_text(key)
            .is_some_and(crate::sidebar_discard_model::has_nonblank_text);
        let state = std::mem::take(&mut self.state);
        self.state = record_send_copy(state, key, message_id, text);
        if had {
            self.thread_texts_revision = self.thread_texts_revision.wrapping_add(1);
        }
    }

    pub fn save_preferences_now(&mut self, preferences: DevicePreferences, changed: DeviceSetting) {
        if self.memory_only || !self.preferences_writable {
            return;
        }
        let outcome = PreferenceWriteOutcome {
            changed,
            preferences,
            file_preferences: self.saved_preferences,
            has_newer_write: false,
            succeeded: false,
        };
        if let Some(commands) = self.commands.as_ref() {
            let command = WriteCommand::Preferences {
                preferences,
                outcome,
            };
            if commands.send(command).is_ok() {
                self.preferences.pending = self.preferences.pending.saturating_add(1);
            } else {
                self.preferences.outcomes.push(outcome);
            }
            return;
        }
        self.preferences.inline.push(PendingPreferenceWrite {
            preferences,
            outcome,
        });
        self.preferences.pending = self.preferences.pending.saturating_add(1);
    }

    pub fn poll(&mut self, now_ms: i64) {
        self.drain_outcomes(now_ms);
        self.drain_preference_outcomes();
        self.drain_preference_reads();
        self.drain_inline_preferences();
        let (schedule, due) = take_due_writes(self.schedule, now_ms);
        self.schedule = schedule;
        if due.any() {
            self.start_write(due, now_ms);
        }
    }

    pub fn flush_now(&mut self, now_ms: i64) {
        self.drain_outcomes(now_ms);
        self.drain_preference_outcomes();
        self.drain_preference_reads();
        self.drain_inline_preferences();
        let (schedule, due) = flush_writes(self.schedule);
        self.schedule = schedule;
        if !due.any() {
            return;
        }
        if self.memory_only {
            return;
        }
        let task = self.task_for(due);
        if let Some(store) = self.inline_store.clone() {
            let (written, failed) = write_task(&store, task);
            self.apply_write_outcome(written, failed, now_ms);
            return;
        }
        self.flush_through_worker(task, due, now_ms, FLUSH_TIMEOUT);
    }

    pub fn shutdown(&mut self, now_ms: i64) {
        let deadline = Instant::now() + WRITER_SHUTDOWN_LIMIT;
        self.drain_outcomes(now_ms);
        self.drain_preference_outcomes();
        self.drain_inline_preferences();
        let (schedule, due) = flush_writes(self.schedule);
        self.schedule = schedule;
        if due.any() && !self.memory_only {
            let task = self.task_for(due);
            if let Some(store) = self.inline_store.clone() {
                let (written, failed) = write_task(&store, task);
                self.apply_write_outcome(written, failed, now_ms);
            } else {
                let remaining = deadline.saturating_duration_since(Instant::now());
                self.flush_through_worker(task, due, now_ms, remaining);
            }
        }
        self.stop_worker();
        let remaining = deadline.saturating_duration_since(Instant::now());
        let finished = match self.done.take() {
            Some(done) => done.recv_timeout(remaining).is_ok(),
            None => false,
        };
        if finished {
            if let Some(join) = self.join.take()
                && join.join().is_err()
            {
                // The state stays in memory when the worker stops on a panic.
            }
        } else {
            // Let go of a slow worker thread when the shutdown limit ends.
            drop(self.join.take());
        }
    }

    fn flush_through_worker(
        &mut self,
        task: WriteTask,
        due: DueWrites,
        now_ms: i64,
        timeout: Duration,
    ) {
        let Some(commands) = self.commands.as_ref() else {
            self.apply_write_outcome(DueWrites::default(), due, now_ms);
            return;
        };
        let (reply_sender, reply) = mpsc::channel();
        let command = WriteCommand::Write {
            task,
            reply: Some(reply_sender),
        };
        if commands.send(command).is_err() {
            self.apply_write_outcome(DueWrites::default(), due, now_ms);
            return;
        }
        match reply.recv_timeout(timeout) {
            Ok((written, failed)) => self.apply_write_outcome(written, failed, now_ms),
            Err(_) => self.apply_write_outcome(DueWrites::default(), due, now_ms),
        }
    }

    fn apply_write_outcome(&mut self, written: DueWrites, failed: DueWrites, now_ms: i64) {
        let (schedule, notify) = record_write_outcomes(self.schedule, written, failed, now_ms);
        self.schedule = schedule;
        self.write_failure_notices = self.write_failure_notices.merge(notify);
    }

    fn stop_worker(&mut self) {
        if let Some(commands) = self.commands.take() {
            // A closed receiver only means the worker already ended.
            let _ = commands.send(WriteCommand::Stop);
        }
    }

    fn drain_outcomes(&mut self, now_ms: i64) {
        while let Ok((written, failed)) = self.outcomes.try_recv() {
            self.apply_write_outcome(written, failed, now_ms);
        }
    }

    fn drain_preference_reads(&mut self) {
        let outcomes: Vec<PreferenceReadOutcome> = self.preference_reads.try_iter().collect();
        for outcome in outcomes {
            self.record_read_outcome(outcome);
        }
    }

    fn record_read_outcome(&mut self, outcome: PreferenceReadOutcome) {
        match &outcome {
            Ok(preferences) => {
                self.saved_preferences = *preferences;
                self.preferences_writable = true;
            }
            Err(_) => {
                self.preferences_writable = false;
            }
        }
        self.pending_read_outcomes.push(outcome);
    }

    fn drain_preference_outcomes(&mut self) {
        while let Ok(mut outcome) = self.preference_outcomes.try_recv() {
            if outcome.succeeded {
                self.saved_preferences = outcome.preferences;
            }
            outcome.file_preferences = self.saved_preferences;
            self.preferences.pending = self.preferences.pending.saturating_sub(1);
            outcome.has_newer_write = self.preferences.pending > 0;
            self.preferences.outcomes.push(outcome);
        }
    }

    fn drain_inline_preferences(&mut self) {
        if self.preferences.inline.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.preferences.inline);
        let store = self.inline_store.clone();
        for mut entry in pending {
            let succeeded = match store.as_ref().map(|store| store.lock()) {
                Some(Ok(guard)) => guard.save_preferences(&entry.preferences).is_ok(),
                _ => false,
            };
            entry.outcome.succeeded = succeeded;
            if succeeded {
                self.saved_preferences = entry.preferences;
            }
            entry.outcome.file_preferences = self.saved_preferences;
            self.preferences.pending = self.preferences.pending.saturating_sub(1);
            entry.outcome.has_newer_write = self.preferences.pending > 0;
            self.preferences.outcomes.push(entry.outcome);
        }
    }

    fn start_write(&mut self, due: DueWrites, now_ms: i64) {
        if self.memory_only {
            return;
        }
        let task = self.task_for(due);
        if let Some(store) = self.inline_store.clone() {
            let (written, failed) = write_task(&store, task);
            self.apply_write_outcome(written, failed, now_ms);
            return;
        }
        let Some(commands) = self.commands.as_ref() else {
            self.apply_write_outcome(DueWrites::default(), due, now_ms);
            return;
        };
        let command = WriteCommand::Write { task, reply: None };
        if commands.send(command).is_err() {
            self.apply_write_outcome(DueWrites::default(), due, now_ms);
        }
    }

    fn task_for(&self, due: DueWrites) -> WriteTask {
        WriteTask {
            sidebar: due.sidebar.then(|| self.state.sidebar.clone()),
            drafts: due.drafts.then(|| self.state.drafts.clone()),
            thread_texts: due.thread_texts.then(|| self.state.thread_texts.clone()),
            last_choice: due
                .last_choice
                .then(|| self.state.last_model_choice.clone()),
        }
    }
}

impl Drop for StateWriteRunner {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn run_writer(
    store: SharedStore,
    commands: Receiver<WriteCommand>,
    outcomes: Sender<(DueWrites, DueWrites)>,
    save_outcomes: Sender<(String, Result<(), SaveBeforeSendError>)>,
    preference_outcomes: Sender<PreferenceWriteOutcome>,
    preference_reads: Sender<PreferenceReadOutcome>,
) {
    while let Ok(command) = commands.recv() {
        match command {
            WriteCommand::Write { task, reply } => {
                let outcome = write_task(&store, task);
                if let Some(reply) = reply {
                    // A closed reply receiver means the flush caller stopped waiting.
                    let _ = reply.send(outcome);
                } else if outcomes.send(outcome).is_err() {
                    break;
                }
            }
            WriteCommand::SaveBeforeSend {
                message_id,
                state,
                save,
            } => {
                let result = match store.lock() {
                    Ok(guard) => save_before_send(&**guard, &state, save).map(|_| ()),
                    Err(_) => Err(SaveBeforeSendError::WriterStopped),
                };
                if save_outcomes.send((message_id, result)).is_err() {
                    break;
                }
            }
            WriteCommand::Preferences {
                preferences,
                mut outcome,
            } => {
                outcome.succeeded = match store.lock() {
                    Ok(guard) => guard.save_preferences(&preferences).is_ok(),
                    Err(_) => false,
                };
                if preference_outcomes.send(outcome).is_err() {
                    break;
                }
            }
            WriteCommand::ReadPreferences => {
                let outcome = match store.lock() {
                    Ok(guard) => guard.read_preferences_checked(),
                    Err(_) => Err(StorageError::new(StorageErrorKind::Read)),
                };
                if preference_reads.send(outcome).is_err() {
                    break;
                }
            }
            WriteCommand::Stop => break,
        }
    }
}

fn write_task(store: &SharedStore, task: WriteTask) -> (DueWrites, DueWrites) {
    let mut failed = DueWrites {
        sidebar: task.sidebar.is_some(),
        drafts: task.drafts.is_some(),
        thread_texts: task.thread_texts.is_some(),
        last_choice: task.last_choice.is_some(),
    };
    let mut written = DueWrites::default();
    let Ok(guard) = store.lock() else {
        return (written, failed);
    };
    if let Some(sidebar) = task.sidebar.as_ref()
        && guard.save_sidebar(sidebar).is_ok()
    {
        failed.sidebar = false;
        written.sidebar = true;
    }
    if let Some(drafts) = task.drafts.as_ref()
        && guard.save_drafts(drafts).is_ok()
    {
        failed.drafts = false;
        written.drafts = true;
    }
    if let Some(thread_texts) = task.thread_texts.as_ref()
        && guard.save_thread_texts(thread_texts).is_ok()
    {
        failed.thread_texts = false;
        written.thread_texts = true;
    }
    if let Some(choice) = task.last_choice.as_ref()
        && guard.save_last_choice(choice.as_ref()).is_ok()
    {
        failed.last_choice = false;
        written.last_choice = true;
    }
    (written, failed)
}

#[cfg(test)]
#[path = "state_writer_tests.rs"]
mod tests;
