use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use raktar_app::local_state::{
    DRAFT_WRITE_DELAY_MS, Draft, LOCAL_STATE_RETRY_DELAY_MS, LocalState, PromotionTarget,
    SavedThreadTexts, SidebarState, THREAD_TEXT_WRITE_DELAY_MS, ThreadTextEntry, ThreadTextKey,
};
use raktar_app::model_choice::LastModelChoice;
use raktar_app::preferences::DevicePreferences;
use raktar_app::saved_text::{SavedTextEffect, SendSave};
use raktar_app::sidebar_discard_model::{
    DISCARD_UNDO_DURATION_MS, DiscardUndoState, apply_undo, discard_draft, discard_thread_text,
};
use raktar_app::state_writer::StateWriteRunner;
use raktar_app::storage::{
    DRAFTS_FILE, FileStateStore, LocalStateStore, StorageError, THREAD_TEXTS_FILE,
};
use raktar_app::window_placement::Placement;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

const WAIT_LIMIT: Duration = Duration::from_secs(5);
const WAIT_STEP: Duration = Duration::from_millis(10);
const START_MS: i64 = 1_000;
const EARLY_CLOSE_MS: i64 = 100;
const DRAFT_SEND_OFFSET_MS: i64 = 100;
const DRAFT_CLOSE_OFFSET_MS: i64 = 150;
const UNDO_DELAY_MS: i64 = DISCARD_UNDO_DURATION_MS - 1_000;
const FAIL_DRAIN_OFFSET_MS: i64 = 100;
const SAMPLE_CREATED_AT_MS: i64 = 1_700_000_000_000;

const ENV_ID: &str = "env-1";
const PROJECT_ID: &str = "project-1";
const DRAFT_ID: &str = "draft-1";
const THREAD_ID: &str = "thread-1";
const PROMOTED_THREAD_ID: &str = "thread-promoted";
const MSG_ID: &str = "msg-1";
const DRAFT_MSG_ID: &str = "msg-draft-1";
const PROVIDER_ID: &str = "provider-alpha";
const MODEL_ID: &str = "model-beta";
const PERMISSION_MODE: &str = "accept_edits";
const DRAFT_TEXT: &str = "saved draft text";
const UNSENT_TEXT: &str = "unsent thread text";
const SENT_TEXT: &str = "in flight message";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-discard-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct FailStore {
    good: FileStateStore,
    bad: FileStateStore,
    fail: Arc<AtomicBool>,
    attempts: Arc<AtomicUsize>,
}

impl LocalStateStore for FailStore {
    fn load_state(&self) -> LocalState {
        self.good.load_state()
    }

    fn load_preferences(&self) -> DevicePreferences {
        self.good.load_preferences()
    }

    fn load_window_placement(&self) -> Option<Placement> {
        self.good.load_window_placement()
    }

    fn save_sidebar(&self, sidebar: &SidebarState) -> Result<(), StorageError> {
        self.good.save_sidebar(sidebar)
    }

    fn save_drafts(&self, drafts: &BTreeMap<String, Draft>) -> Result<(), StorageError> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return self.bad.save_drafts(drafts);
        }
        self.good.save_drafts(drafts)
    }

    fn save_thread_texts(&self, thread_texts: &SavedThreadTexts) -> Result<(), StorageError> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return self.bad.save_thread_texts(thread_texts);
        }
        self.good.save_thread_texts(thread_texts)
    }

    fn load_last_choice(&self) -> Option<LastModelChoice> {
        self.good.load_last_choice()
    }

    fn save_last_choice(&self, choice: Option<&LastModelChoice>) -> Result<(), StorageError> {
        self.good.save_last_choice(choice)
    }

    fn save_preferences(&self, preferences: &DevicePreferences) -> Result<(), StorageError> {
        self.good.save_preferences(preferences)
    }

    fn save_window_placement(&self, placement: &Placement) -> Result<(), StorageError> {
        self.good.save_window_placement(placement)
    }
}

struct RetryHarness {
    _dir: TempDir,
    good: FileStateStore,
    fail: Arc<AtomicBool>,
    attempts: Arc<AtomicUsize>,
}

impl RetryHarness {
    fn new(name: &str) -> (Self, FailStore) {
        let dir = TempDir::new(name);
        let blocker = dir.path().join("blocker");
        fs::write(&blocker, b"not a folder").expect("write blocker");
        let good = FileStateStore::new(dir.path().join("good"));
        let fail = Arc::new(AtomicBool::new(false));
        let attempts = Arc::new(AtomicUsize::new(0));
        let store = FailStore {
            good: good.clone(),
            bad: FileStateStore::new(&blocker),
            fail: Arc::clone(&fail),
            attempts: Arc::clone(&attempts),
        };
        (
            Self {
                _dir: dir,
                good,
                fail,
                attempts,
            },
            store,
        )
    }
}

fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < WAIT_LIMIT {
        if condition() {
            return true;
        }
        thread::sleep(WAIT_STEP);
    }
    condition()
}

fn wait_for_retry_schedule(
    runner: &mut StateWriteRunner,
    attempts: &AtomicUsize,
    due_ms: i64,
    drain_ms: i64,
) {
    runner.poll(due_ms);
    assert!(wait_for(|| attempts.load(Ordering::SeqCst) >= 1));
    assert!(wait_for(|| {
        runner.poll(drain_ms);
        runner.has_pending_writes()
    }));
}

fn sample_draft() -> Draft {
    Draft {
        draft_id: DRAFT_ID.to_string(),
        environment_id: ENV_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: SAMPLE_CREATED_AT_MS,
        text: DRAFT_TEXT.to_string(),
        configured_provider: Some(PROVIDER_ID.to_string()),
        model: Some(MODEL_ID.to_string()),
        permission_mode: Some(PERMISSION_MODE.to_string()),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn thread_key() -> ThreadTextKey {
    ThreadTextKey::new(ENV_ID, THREAD_ID)
}

fn state_with_draft(draft: &Draft) -> LocalState {
    let mut state = LocalState::default();
    state.drafts.insert(draft.draft_id.clone(), draft.clone());
    state
}

fn state_with_thread_entries(entries: Vec<ThreadTextEntry>) -> LocalState {
    let mut state = LocalState::default();
    state.thread_texts.environments.insert(
        ENV_ID.to_string(),
        BTreeMap::from([(THREAD_ID.to_string(), entries)]),
    );
    state
}

fn unsent_entry(text: &str) -> ThreadTextEntry {
    ThreadTextEntry {
        text: text.to_string(),
        message_id: None,
        notice_offered: false,
        sent_this_run: false,
    }
}

fn send_copy_entry(text: &str, message_id: &str) -> ThreadTextEntry {
    ThreadTextEntry {
        text: text.to_string(),
        message_id: Some(message_id.to_string()),
        notice_offered: false,
        sent_this_run: true,
    }
}

fn seed_draft_runner(store: &FileStateStore) -> (Draft, StateWriteRunner) {
    let draft = sample_draft();
    let state = state_with_draft(&draft);
    store.save_drafts(&state.drafts).expect("seed drafts");
    (draft, StateWriteRunner::new(state, store.clone()))
}

fn seed_thread_runner(store: &FileStateStore, entries: Vec<ThreadTextEntry>) -> StateWriteRunner {
    let state = state_with_thread_entries(entries);
    store
        .save_thread_texts(&state.thread_texts)
        .expect("seed thread texts");
    StateWriteRunner::new(state, store.clone())
}

fn seed_draft_and_thread_runner(
    store: &FileStateStore,
    entries: Vec<ThreadTextEntry>,
) -> StateWriteRunner {
    let mut state = state_with_draft(&sample_draft());
    state.thread_texts.environments.insert(
        ENV_ID.to_string(),
        BTreeMap::from([(THREAD_ID.to_string(), entries)]),
    );
    store.save_drafts(&state.drafts).expect("seed drafts");
    store
        .save_thread_texts(&state.thread_texts)
        .expect("seed thread texts");
    StateWriteRunner::new(state, store.clone())
}

fn send_draft_before_thread_flush(runner: &mut StateWriteRunner) {
    let target = PromotionTarget {
        environment_id: ENV_ID.to_string(),
        thread_id: PROMOTED_THREAD_ID.to_string(),
    };
    runner.link_draft_now(DRAFT_ID, target.clone(), DRAFT_MSG_ID);
    runner.save_before_send_now(
        DRAFT_MSG_ID.to_string(),
        SendSave::Draft {
            draft_id: DRAFT_ID.to_string(),
            target,
            message_id: DRAFT_MSG_ID.to_string(),
        },
    );
    let mut saved = false;
    assert!(wait_for(|| {
        let outcomes = runner.take_save_outcomes();
        if let Some((id, result)) = outcomes.into_iter().next() {
            assert_eq!(id, DRAFT_MSG_ID);
            assert!(result.is_ok());
            saved = true;
        }
        saved
    }));
}

fn apply_restored_thread_texts(
    runner: &mut StateWriteRunner,
    restored: Vec<(ThreadTextKey, String)>,
    now_ms: i64,
) {
    assert_eq!(restored.len(), 1);
    for (key, text) in restored {
        runner.set_thread_text(&key, text, now_ms);
    }
}

fn loaded_unsent(store: &FileStateStore, key: &ThreadTextKey) -> Option<String> {
    store
        .load_state()
        .thread_texts
        .unsent_text(key)
        .map(str::to_string)
}

#[test]
fn spec14_b27_b28_spec09_b70_b71_discard_draft_waits_300ms_and_persists_removal() {
    let dir = TempDir::new("draft-discard");
    let store = FileStateStore::new(dir.path());
    let (draft, mut runner) = seed_draft_runner(&store);
    let outcome = discard_draft(
        runner.state().clone(),
        DiscardUndoState::new(),
        DRAFT_ID,
        None,
        false,
        START_MS,
    );
    assert!(outcome.discarded);
    runner.set_drafts(outcome.state.drafts, START_MS);
    assert!(!runner.state().drafts.contains_key(DRAFT_ID));
    runner.poll(START_MS + DRAFT_WRITE_DELAY_MS - 1);
    assert_eq!(store.load_state().drafts.get(DRAFT_ID), Some(&draft));
    runner.poll(START_MS + DRAFT_WRITE_DELAY_MS);
    assert!(wait_for(|| !store
        .load_state()
        .drafts
        .contains_key(DRAFT_ID)));
    runner.shutdown(START_MS + DRAFT_WRITE_DELAY_MS + 1);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert!(!reloaded.drafts.contains_key(DRAFT_ID));
}

#[test]
fn spec14_b27_b28_spec09_b70_b71_undo_draft_restores_choices_and_persists() {
    let dir = TempDir::new("draft-undo");
    let store = FileStateStore::new(dir.path());
    let (draft, mut runner) = seed_draft_runner(&store);
    let discarded = discard_draft(
        runner.state().clone(),
        DiscardUndoState::new(),
        DRAFT_ID,
        None,
        false,
        START_MS,
    );
    runner.set_drafts(discarded.state.drafts, START_MS);
    runner.poll(START_MS + DRAFT_WRITE_DELAY_MS);
    assert!(wait_for(|| !store
        .load_state()
        .drafts
        .contains_key(DRAFT_ID)));
    let undo_ms = START_MS + UNDO_DELAY_MS;
    let restored = apply_undo(runner.state().clone(), discarded.undo, undo_ms);
    assert!(restored.conflicts.is_empty());
    assert_eq!(restored.restored_draft_ids, vec![DRAFT_ID.to_string()]);
    runner.set_drafts(restored.state.drafts, undo_ms);
    assert_eq!(runner.state().drafts.get(DRAFT_ID), Some(&draft));
    runner.poll(undo_ms + DRAFT_WRITE_DELAY_MS - 1);
    assert!(!store.load_state().drafts.contains_key(DRAFT_ID));
    runner.poll(undo_ms + DRAFT_WRITE_DELAY_MS);
    assert!(wait_for(|| {
        store.load_state().drafts.get(DRAFT_ID) == Some(&draft)
    }));
    runner.shutdown(undo_ms + DRAFT_WRITE_DELAY_MS + 1);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(reloaded.drafts.get(DRAFT_ID), Some(&draft));
}

#[test]
fn spec14_b27_b28_spec09_b70_b71_shutdown_in_undo_window_flushes_draft_removal() {
    let dir = TempDir::new("draft-shutdown");
    let store = FileStateStore::new(dir.path());
    let (draft, mut runner) = seed_draft_runner(&store);
    let discarded = discard_draft(
        runner.state().clone(),
        DiscardUndoState::new(),
        DRAFT_ID,
        None,
        false,
        START_MS,
    );
    runner.set_drafts(discarded.state.drafts, START_MS);
    assert_eq!(store.load_state().drafts.get(DRAFT_ID), Some(&draft));
    runner.shutdown(START_MS + EARLY_CLOSE_MS);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert!(!reloaded.drafts.contains_key(DRAFT_ID));
}

#[test]
fn spec14_b166_b27_b28_spec09_b72_b71_discard_thread_text_keeps_send_copy() {
    let dir = TempDir::new("thread-discard");
    let store = FileStateStore::new(dir.path());
    let key = thread_key();
    let entries = vec![
        send_copy_entry(SENT_TEXT, MSG_ID),
        unsent_entry(UNSENT_TEXT),
    ];
    let mut runner = seed_thread_runner(&store, entries);
    let outcome = discard_thread_text(
        runner.state().clone(),
        DiscardUndoState::new(),
        &key,
        None,
        false,
        START_MS,
    );
    assert!(outcome.discarded);
    assert_eq!(runner.thread_texts_revision(), 0);
    runner.set_thread_text(&key, String::new(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 1);
    assert_eq!(runner.state().thread_texts.unsent_text(&key), None);
    assert_eq!(
        runner.state().thread_texts.send_copy(&key, MSG_ID),
        Some(SENT_TEXT)
    );
    runner.poll(START_MS + THREAD_TEXT_WRITE_DELAY_MS - 1);
    assert_eq!(
        store.load_state().thread_texts.unsent_text(&key),
        Some(UNSENT_TEXT)
    );
    runner.poll(START_MS + THREAD_TEXT_WRITE_DELAY_MS);
    assert!(wait_for(|| {
        let loaded = store.load_state();
        loaded.thread_texts.unsent_text(&key).is_none()
            && loaded.thread_texts.send_copy(&key, MSG_ID) == Some(SENT_TEXT)
    }));
    runner.shutdown(START_MS + THREAD_TEXT_WRITE_DELAY_MS + 1);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(reloaded.thread_texts.unsent_text(&key), None);
    assert_eq!(
        reloaded.thread_texts.send_copy(&key, MSG_ID),
        Some(SENT_TEXT)
    );
}

#[test]
fn spec14_b166_b27_b28_spec09_b72_b71_undo_thread_text_restores_memory_and_disk() {
    let dir = TempDir::new("thread-undo");
    let store = FileStateStore::new(dir.path());
    let key = thread_key();
    let mut runner = seed_thread_runner(&store, vec![unsent_entry(UNSENT_TEXT)]);
    let discarded = discard_thread_text(
        runner.state().clone(),
        DiscardUndoState::new(),
        &key,
        None,
        false,
        START_MS,
    );
    runner.set_thread_text(&key, String::new(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 1);
    runner.poll(START_MS + THREAD_TEXT_WRITE_DELAY_MS);
    assert!(wait_for(|| {
        store.load_state().thread_texts.unsent_text(&key).is_none()
    }));
    let undo_ms = START_MS + UNDO_DELAY_MS;
    let restored = apply_undo(runner.state().clone(), discarded.undo, undo_ms);
    assert!(restored.conflicts.is_empty());
    apply_restored_thread_texts(&mut runner, restored.restored_thread_texts, undo_ms);
    assert_eq!(runner.thread_texts_revision(), 2);
    assert_eq!(
        runner.state().thread_texts.unsent_text(&key),
        Some(UNSENT_TEXT)
    );
    runner.poll(undo_ms + THREAD_TEXT_WRITE_DELAY_MS - 1);
    assert_eq!(store.load_state().thread_texts.unsent_text(&key), None);
    runner.poll(undo_ms + THREAD_TEXT_WRITE_DELAY_MS);
    assert!(wait_for(|| {
        store.load_state().thread_texts.unsent_text(&key) == Some(UNSENT_TEXT)
    }));
    runner.shutdown(undo_ms + THREAD_TEXT_WRITE_DELAY_MS + 1);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(reloaded.thread_texts.unsent_text(&key), Some(UNSENT_TEXT));
}

#[test]
fn spec14_b166_b27_spec09_b72_b71_shutdown_in_undo_window_flushes_thread_removal() {
    let dir = TempDir::new("thread-shutdown");
    let store = FileStateStore::new(dir.path());
    let key = thread_key();
    let mut runner = seed_thread_runner(&store, vec![unsent_entry(UNSENT_TEXT)]);
    let discarded = discard_thread_text(
        runner.state().clone(),
        DiscardUndoState::new(),
        &key,
        None,
        false,
        START_MS,
    );
    assert!(discarded.discarded);
    runner.set_thread_text(&key, String::new(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 1);
    assert_eq!(
        store.load_state().thread_texts.unsent_text(&key),
        Some(UNSENT_TEXT)
    );
    runner.shutdown(START_MS + EARLY_CLOSE_MS);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(reloaded.thread_texts.unsent_text(&key), None);
}

#[test]
fn z2_thread_discard_before_draft_first_send_persists_after_shutdown() {
    let dir = TempDir::new("z2-discard-draft-send");
    let store = FileStateStore::new(dir.path());
    let key = thread_key();
    let mut runner = seed_draft_and_thread_runner(&store, vec![unsent_entry(UNSENT_TEXT)]);
    runner.set_thread_text(&key, String::new(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 1);
    runner.poll(START_MS + DRAFT_SEND_OFFSET_MS);
    assert_eq!(loaded_unsent(&store, &key).as_deref(), Some(UNSENT_TEXT));
    send_draft_before_thread_flush(&mut runner);
    assert!(runner.has_pending_writes());
    runner.shutdown(START_MS + DRAFT_CLOSE_OFFSET_MS);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(reloaded.thread_texts.unsent_text(&key), None);
}

#[test]
fn z2_thread_undo_before_draft_first_send_persists_after_shutdown() {
    let dir = TempDir::new("z2-undo-draft-send");
    let store = FileStateStore::new(dir.path());
    let key = thread_key();
    let mut runner = seed_draft_and_thread_runner(&store, vec![unsent_entry(UNSENT_TEXT)]);
    runner.set_thread_text(&key, String::new(), START_MS);
    runner.flush_now(START_MS + 1);
    assert_eq!(loaded_unsent(&store, &key), None);
    let undo_ms = START_MS + UNDO_DELAY_MS;
    runner.set_thread_text(&key, UNSENT_TEXT.to_string(), undo_ms);
    assert_eq!(runner.thread_texts_revision(), 2);
    runner.poll(undo_ms + DRAFT_SEND_OFFSET_MS);
    assert_eq!(loaded_unsent(&store, &key), None);
    send_draft_before_thread_flush(&mut runner);
    assert!(runner.has_pending_writes());
    runner.shutdown(undo_ms + DRAFT_CLOSE_OFFSET_MS);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(reloaded.thread_texts.unsent_text(&key), Some(UNSENT_TEXT));
}

#[test]
fn spec14_b166_thread_texts_revision_tracks_empty_transitions_and_send_copy() {
    let key = thread_key();
    let mut runner = StateWriteRunner::memory_only(LocalState::default());
    assert_eq!(runner.thread_texts_revision(), 0);
    runner.set_thread_text(&key, "   \t".to_string(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 0);
    runner.set_thread_text(&key, "first".to_string(), START_MS + 1);
    assert_eq!(runner.thread_texts_revision(), 1);
    runner.set_thread_text(&key, "first line".to_string(), START_MS + 2);
    assert_eq!(runner.thread_texts_revision(), 1);
    runner.set_thread_text(&key, String::new(), START_MS + 3);
    assert_eq!(runner.thread_texts_revision(), 2);
    runner.set_thread_text(&key, "second".to_string(), START_MS + 4);
    assert_eq!(runner.thread_texts_revision(), 3);
    runner.set_thread_text(&key, "  ".to_string(), START_MS + 5);
    assert_eq!(runner.thread_texts_revision(), 4);
    runner.set_thread_text(&key, "queued".to_string(), START_MS + 6);
    assert_eq!(runner.thread_texts_revision(), 5);
    runner.record_sent_copy(&key, MSG_ID, "queued");
    assert_eq!(runner.thread_texts_revision(), 6);
    let effect = runner.fail_send_now(&key, MSG_ID, START_MS + 7);
    assert!(matches!(
        effect,
        Some(SavedTextEffect::PutInComposer { .. })
    ));
    assert_eq!(runner.thread_texts_revision(), 7);
}

#[test]
fn spec14_b166_thread_texts_revision_bumps_on_discard_and_undo() {
    let key = thread_key();
    let state = state_with_thread_entries(vec![unsent_entry(UNSENT_TEXT)]);
    let mut runner = StateWriteRunner::memory_only(state);
    assert_eq!(runner.thread_texts_revision(), 0);
    let discarded = discard_thread_text(
        runner.state().clone(),
        DiscardUndoState::new(),
        &key,
        None,
        false,
        START_MS,
    );
    assert!(discarded.discarded);
    runner.set_thread_text(&key, String::new(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 1);
    let undo_ms = START_MS + UNDO_DELAY_MS;
    let restored = apply_undo(runner.state().clone(), discarded.undo, undo_ms);
    apply_restored_thread_texts(&mut runner, restored.restored_thread_texts, undo_ms);
    assert_eq!(runner.thread_texts_revision(), 2);
}

#[test]
fn spec14_e11_corrupt_drafts_and_thread_texts_load_as_empty_defaults() {
    let dir = TempDir::new("corrupt-files");
    fs::write(dir.path().join(DRAFTS_FILE), b"{not json").expect("write corrupt drafts");
    fs::write(dir.path().join(THREAD_TEXTS_FILE), b"{not json")
        .expect("write corrupt thread texts");
    let loaded = FileStateStore::new(dir.path()).load_state();
    assert!(loaded.drafts.is_empty());
    assert_eq!(loaded.thread_texts, SavedThreadTexts::default());
}

#[test]
fn spec14_e11_invalid_drafts_and_thread_texts_shapes_load_as_empty_defaults() {
    let dir = TempDir::new("invalid-shapes");
    let bad_drafts = br#"{"wrong":{"draft_id":"d1","environment_id":"env-1","project_id":"p1","created_at_ms":1,"text":"x"}}"#;
    let bad_texts = br#"{"environments":{"env-1":{"t1":[{"text":""}]}}}"#;
    fs::write(dir.path().join(DRAFTS_FILE), bad_drafts).expect("write invalid drafts");
    fs::write(dir.path().join(THREAD_TEXTS_FILE), bad_texts).expect("write invalid texts");
    let loaded = FileStateStore::new(dir.path()).load_state();
    assert!(loaded.drafts.is_empty());
    assert_eq!(loaded.thread_texts, SavedThreadTexts::default());
}

#[test]
fn spec14_e12_failed_draft_discard_retries_after_500ms_and_persists() {
    let (harness, store) = RetryHarness::new("retry-draft-discard");
    let draft = sample_draft();
    let state = state_with_draft(&draft);
    harness
        .good
        .save_drafts(&state.drafts)
        .expect("seed drafts");
    harness.fail.store(true, Ordering::SeqCst);
    let mut runner = StateWriteRunner::new(state, store);
    let discarded = discard_draft(
        runner.state().clone(),
        DiscardUndoState::new(),
        DRAFT_ID,
        None,
        false,
        START_MS,
    );
    runner.set_drafts(discarded.state.drafts, START_MS);
    let due_ms = START_MS + DRAFT_WRITE_DELAY_MS;
    let drain_ms = due_ms + FAIL_DRAIN_OFFSET_MS;
    wait_for_retry_schedule(&mut runner, &harness.attempts, due_ms, drain_ms);
    assert!(!runner.state().drafts.contains_key(DRAFT_ID));
    assert_eq!(harness.good.load_state().drafts.get(DRAFT_ID), Some(&draft));
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS - 1);
    assert_eq!(harness.good.load_state().drafts.get(DRAFT_ID), Some(&draft));
    harness.fail.store(false, Ordering::SeqCst);
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS);
    assert!(wait_for(|| {
        !harness.good.load_state().drafts.contains_key(DRAFT_ID)
    }));
    runner.shutdown(drain_ms + LOCAL_STATE_RETRY_DELAY_MS + 1);
}

#[test]
fn spec14_e12_failed_draft_undo_retries_after_500ms_and_persists() {
    let (harness, store) = RetryHarness::new("retry-draft-undo");
    let draft = sample_draft();
    let state = state_with_draft(&draft);
    harness
        .good
        .save_drafts(&state.drafts)
        .expect("seed drafts");
    let mut runner = StateWriteRunner::new(state, store);
    let discarded = discard_draft(
        runner.state().clone(),
        DiscardUndoState::new(),
        DRAFT_ID,
        None,
        false,
        START_MS,
    );
    runner.set_drafts(discarded.state.drafts, START_MS);
    runner.flush_now(START_MS + 1);
    assert!(!harness.good.load_state().drafts.contains_key(DRAFT_ID));
    harness.attempts.store(0, Ordering::SeqCst);
    harness.fail.store(true, Ordering::SeqCst);
    let undo_ms = START_MS + UNDO_DELAY_MS;
    let restored = apply_undo(runner.state().clone(), discarded.undo, undo_ms);
    runner.set_drafts(restored.state.drafts, undo_ms);
    let due_ms = undo_ms + DRAFT_WRITE_DELAY_MS;
    let drain_ms = due_ms + FAIL_DRAIN_OFFSET_MS;
    wait_for_retry_schedule(&mut runner, &harness.attempts, due_ms, drain_ms);
    assert_eq!(runner.state().drafts.get(DRAFT_ID), Some(&draft));
    assert!(!harness.good.load_state().drafts.contains_key(DRAFT_ID));
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS - 1);
    assert!(!harness.good.load_state().drafts.contains_key(DRAFT_ID));
    harness.fail.store(false, Ordering::SeqCst);
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS);
    assert!(wait_for(|| {
        harness.good.load_state().drafts.get(DRAFT_ID) == Some(&draft)
    }));
    runner.shutdown(drain_ms + LOCAL_STATE_RETRY_DELAY_MS + 1);
}

#[test]
fn spec14_e12_failed_thread_discard_retries_after_500ms_and_persists() {
    let (harness, store) = RetryHarness::new("retry-thread-discard");
    let key = thread_key();
    let state = state_with_thread_entries(vec![unsent_entry(UNSENT_TEXT)]);
    harness
        .good
        .save_thread_texts(&state.thread_texts)
        .expect("seed thread texts");
    harness.fail.store(true, Ordering::SeqCst);
    let mut runner = StateWriteRunner::new(state, store);
    let discarded = discard_thread_text(
        runner.state().clone(),
        DiscardUndoState::new(),
        &key,
        None,
        false,
        START_MS,
    );
    assert!(discarded.discarded);
    runner.set_thread_text(&key, String::new(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 1);
    let due_ms = START_MS + THREAD_TEXT_WRITE_DELAY_MS;
    let drain_ms = due_ms + FAIL_DRAIN_OFFSET_MS;
    wait_for_retry_schedule(&mut runner, &harness.attempts, due_ms, drain_ms);
    assert_eq!(runner.state().thread_texts.unsent_text(&key), None);
    assert_eq!(
        loaded_unsent(&harness.good, &key).as_deref(),
        Some(UNSENT_TEXT)
    );
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS - 1);
    assert_eq!(
        loaded_unsent(&harness.good, &key).as_deref(),
        Some(UNSENT_TEXT)
    );
    harness.fail.store(false, Ordering::SeqCst);
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS);
    assert!(wait_for(|| loaded_unsent(&harness.good, &key).is_none()));
    runner.shutdown(drain_ms + LOCAL_STATE_RETRY_DELAY_MS + 1);
}

#[test]
fn spec14_e12_failed_thread_undo_retries_after_500ms_and_persists() {
    let (harness, store) = RetryHarness::new("retry-thread-undo");
    let key = thread_key();
    let state = state_with_thread_entries(vec![unsent_entry(UNSENT_TEXT)]);
    harness
        .good
        .save_thread_texts(&state.thread_texts)
        .expect("seed thread texts");
    let mut runner = StateWriteRunner::new(state, store);
    let discarded = discard_thread_text(
        runner.state().clone(),
        DiscardUndoState::new(),
        &key,
        None,
        false,
        START_MS,
    );
    assert!(discarded.discarded);
    runner.set_thread_text(&key, String::new(), START_MS);
    assert_eq!(runner.thread_texts_revision(), 1);
    runner.flush_now(START_MS + 1);
    assert_eq!(loaded_unsent(&harness.good, &key), None);
    harness.attempts.store(0, Ordering::SeqCst);
    harness.fail.store(true, Ordering::SeqCst);
    let undo_ms = START_MS + UNDO_DELAY_MS;
    let restored = apply_undo(runner.state().clone(), discarded.undo, undo_ms);
    apply_restored_thread_texts(&mut runner, restored.restored_thread_texts, undo_ms);
    assert_eq!(runner.thread_texts_revision(), 2);
    let due_ms = undo_ms + THREAD_TEXT_WRITE_DELAY_MS;
    let drain_ms = due_ms + FAIL_DRAIN_OFFSET_MS;
    wait_for_retry_schedule(&mut runner, &harness.attempts, due_ms, drain_ms);
    assert_eq!(
        runner.state().thread_texts.unsent_text(&key),
        Some(UNSENT_TEXT)
    );
    assert_eq!(loaded_unsent(&harness.good, &key), None);
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS - 1);
    assert_eq!(loaded_unsent(&harness.good, &key), None);
    harness.fail.store(false, Ordering::SeqCst);
    runner.poll(drain_ms + LOCAL_STATE_RETRY_DELAY_MS);
    assert!(wait_for(|| {
        loaded_unsent(&harness.good, &key).as_deref() == Some(UNSENT_TEXT)
    }));
    runner.shutdown(drain_ms + LOCAL_STATE_RETRY_DELAY_MS + 1);
}
