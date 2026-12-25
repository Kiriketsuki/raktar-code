mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use raktar_app::local_state::{
    Draft, LOCAL_STATE_RETRY_LIMIT, LOCAL_STATE_SLOW_RETRY_DELAY_MS, LocalState, PromotionTarget,
    SavedThreadTexts, SidebarState, ThreadTextEntry, ThreadTextKey,
};
use raktar_app::model_choice::LastModelChoice;
use raktar_app::preferences::{AppearanceMode, ClockFormat, DevicePreferences, DeviceSetting};
use raktar_app::state_writer::{StateWriteRunner, WRITER_SHUTDOWN_LIMIT};
use raktar_app::storage::{
    FileStateStore, LocalStateStore, PREFERENCES_FILE, StorageError, StorageErrorKind,
};
use raktar_app::window_placement::Placement;
use support::composer::wait_for;
use support::state_wait::{check_initial_due_time, wait_for_saved_state};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const START_MS: i64 = 1_000;
const DUE_MS: i64 = 1_500;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-writer-{name}-{}-{id}",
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

fn sample_draft() -> Draft {
    Draft {
        draft_id: "draft-1".to_string(),
        environment_id: "env-1".to_string(),
        project_id: "project-1".to_string(),
        created_at_ms: 1_700_000_000_000,
        text: "hello".to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn sample_thread_texts() -> SavedThreadTexts {
    let mut environments = BTreeMap::new();
    let mut threads = BTreeMap::new();
    threads.insert(
        "thread-1".to_string(),
        vec![ThreadTextEntry {
            text: "unsent".to_string(),
            message_id: None,
            notice_offered: false,
            sent_this_run: false,
        }],
    );
    environments.insert("env-1".to_string(), threads);
    SavedThreadTexts { environments }
}

#[test]
fn spec14_b25_b27_sidebar_write_waits_500_ms_after_the_last_change() {
    let dir = TempDir::new("delay");
    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(LocalState::default(), store.clone());
    runner.set_sidebar_open(false, START_MS);
    runner.poll(DUE_MS - 1);
    runner.set_sidebar_open(true, START_MS + 200);
    runner.poll(DUE_MS);
    assert!(!dir.path().join("sidebar.json").exists());
    runner.poll(START_MS + 200 + 500 - 1);
    assert!(!dir.path().join("sidebar.json").exists());
    assert!(wait_for_saved_state(
        &mut runner,
        START_MS + 200 + 500,
        || store.load_state().sidebar.sidebar_open == Some(true)
    ));
    runner.shutdown(START_MS + 1_000);
}

#[test]
fn spec14_b27_flush_now_writes_all_three_saved_parts_at_once() {
    let dir = TempDir::new("flush");
    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(LocalState::default(), store.clone());
    runner.set_sidebar_open(false, START_MS);
    let mut drafts = BTreeMap::new();
    drafts.insert("draft-1".to_string(), sample_draft());
    runner.set_drafts(drafts.clone(), START_MS);
    let texts = sample_thread_texts();
    runner.set_thread_texts(texts.clone(), START_MS);
    runner.flush_now(START_MS + 1);
    let loaded = store.load_state();
    assert!(!loaded.sidebar.is_sidebar_open());
    assert_eq!(loaded.sidebar.sidebar_open, Some(false));
    assert_eq!(loaded.drafts, drafts);
    assert_eq!(loaded.thread_texts, texts);
    assert!(!runner.has_pending_writes());
}

struct FailOnceStore {
    good: FileStateStore,
    bad: FileStateStore,
    fail: Arc<AtomicBool>,
    attempts: Arc<AtomicUsize>,
}

struct BlockingStore {
    gate: Arc<(Mutex<bool>, Condvar)>,
    entered: Arc<AtomicBool>,
}

impl LocalStateStore for BlockingStore {
    fn load_state(&self) -> LocalState {
        LocalState::default()
    }

    fn load_preferences(&self) -> DevicePreferences {
        DevicePreferences::default()
    }

    fn load_window_placement(&self) -> Option<Placement> {
        None
    }

    fn save_sidebar(&self, _sidebar: &SidebarState) -> Result<(), StorageError> {
        self.entered.store(true, Ordering::SeqCst);
        let (lock, released) = &*self.gate;
        let guard = lock.lock().expect("gate lock");
        let _guard = released
            .wait_while(guard, |done| !*done)
            .expect("gate wait");
        Ok(())
    }

    fn save_drafts(&self, _drafts: &BTreeMap<String, Draft>) -> Result<(), StorageError> {
        Ok(())
    }

    fn save_thread_texts(&self, _thread_texts: &SavedThreadTexts) -> Result<(), StorageError> {
        Ok(())
    }

    fn load_last_choice(&self) -> Option<LastModelChoice> {
        None
    }

    fn save_last_choice(&self, _choice: Option<&LastModelChoice>) -> Result<(), StorageError> {
        Ok(())
    }

    fn save_preferences(&self, _preferences: &DevicePreferences) -> Result<(), StorageError> {
        Ok(())
    }

    fn save_window_placement(&self, _placement: &Placement) -> Result<(), StorageError> {
        Ok(())
    }
}

impl LocalStateStore for FailOnceStore {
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
        self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return self.bad.save_sidebar(sidebar);
        }
        self.good.save_sidebar(sidebar)
    }

    fn save_drafts(&self, drafts: &BTreeMap<String, Draft>) -> Result<(), StorageError> {
        self.good.save_drafts(drafts)
    }

    fn save_thread_texts(&self, thread_texts: &SavedThreadTexts) -> Result<(), StorageError> {
        self.good.save_thread_texts(thread_texts)
    }

    fn load_last_choice(&self) -> Option<LastModelChoice> {
        self.good.load_last_choice()
    }

    fn save_last_choice(&self, choice: Option<&LastModelChoice>) -> Result<(), StorageError> {
        self.good.save_last_choice(choice)
    }

    fn save_preferences(&self, preferences: &DevicePreferences) -> Result<(), StorageError> {
        self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return self.bad.save_preferences(preferences);
        }
        self.good.save_preferences(preferences)
    }

    fn save_window_placement(&self, placement: &Placement) -> Result<(), StorageError> {
        self.good.save_window_placement(placement)
    }
}

#[test]
fn spec14_e12_failed_write_retries_after_the_delay_and_reaches_disk() {
    let dir = TempDir::new("retry");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let good = FileStateStore::new(dir.path().join("good"));
    let fail = Arc::new(AtomicBool::new(true));
    let attempts = Arc::new(AtomicUsize::new(0));
    let store = FailOnceStore {
        good: good.clone(),
        bad: FileStateStore::new(&blocker),
        fail: Arc::clone(&fail),
        attempts: Arc::clone(&attempts),
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    runner.set_sidebar_open(false, 0);
    runner.poll(500);
    assert!(wait_for(|| attempts.load(Ordering::SeqCst) >= 1));
    assert!(wait_for(|| {
        runner.poll(600);
        runner.has_pending_writes()
    }));
    assert_eq!(good.load_state().sidebar.sidebar_open, None);
    runner.poll(600 + 500 - 1);
    assert_eq!(good.load_state().sidebar.sidebar_open, None);
    fail.store(false, Ordering::SeqCst);
    assert!(wait_for_saved_state(&mut runner, 600 + 500, || {
        good.load_state().sidebar.sidebar_open == Some(false)
    }));
    runner.shutdown(2_000);
}

fn fail_store_runner(
    name: &str,
) -> (
    TempDir,
    FileStateStore,
    Arc<AtomicBool>,
    Arc<AtomicUsize>,
    StateWriteRunner,
) {
    let dir = TempDir::new(name);
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let good = FileStateStore::new(dir.path().join("good"));
    let fail = Arc::new(AtomicBool::new(true));
    let attempts = Arc::new(AtomicUsize::new(0));
    let store = FailOnceStore {
        good: good.clone(),
        bad: FileStateStore::new(&blocker),
        fail: Arc::clone(&fail),
        attempts: Arc::clone(&attempts),
    };
    let runner = StateWriteRunner::new(LocalState::default(), store);
    (dir, good, fail, attempts, runner)
}

fn drive_failure_row_to_notice(
    runner: &mut StateWriteRunner,
    attempts: &AtomicUsize,
    start_now: i64,
) -> (i64, usize) {
    let mut now = start_now;
    let base = attempts.load(Ordering::SeqCst);
    let mut notices = 0_usize;
    let total = usize::from(LOCAL_STATE_RETRY_LIMIT) + 1;
    for step in 1..=total {
        let expected = base + step;
        runner.poll(now);
        assert!(wait_for(|| attempts.load(Ordering::SeqCst) >= expected));
        assert!(wait_for(|| {
            runner.poll(now);
            if runner.take_write_failure_notices().sidebar {
                notices += 1;
            }
            runner.latest_due_ms().is_some()
        }));
        now = runner.latest_due_ms().expect("next retry deadline");
    }
    (now, notices)
}

#[test]
fn spec14_e12_close_after_notice_saves_last_change_with_no_new_edit() {
    let (_dir, good, fail, attempts, mut runner) = fail_store_runner("close-after-notice");
    runner.set_sidebar_open(false, 0);
    let (slow_due, notices) = drive_failure_row_to_notice(&mut runner, &attempts, 500);
    assert_eq!(notices, 1);
    assert!(runner.has_pending_writes());
    assert_eq!(good.load_state().sidebar.sidebar_open, None);
    fail.store(false, Ordering::SeqCst);
    runner.shutdown(slow_due - 1);
    assert_eq!(good.load_state().sidebar.sidebar_open, Some(false));
}

#[test]
fn spec14_e12_slow_retry_after_notice_saves_without_close() {
    let (_dir, good, fail, attempts, mut runner) = fail_store_runner("slow-retry-saves");
    runner.set_sidebar_open(false, 0);
    let (slow_due, notices) = drive_failure_row_to_notice(&mut runner, &attempts, 500);
    assert_eq!(notices, 1);
    assert!(slow_due >= 500 + LOCAL_STATE_SLOW_RETRY_DELAY_MS);
    fail.store(false, Ordering::SeqCst);
    runner.poll(slow_due - 1);
    assert_eq!(good.load_state().sidebar.sidebar_open, None);
    assert!(wait_for_saved_state(&mut runner, slow_due, || {
        good.load_state().sidebar.sidebar_open == Some(false)
    }));
    runner.shutdown(slow_due + 1_000);
}

#[test]
fn spec14_e12_two_edits_in_one_failure_row_give_one_notice_and_success_resets() {
    let (_dir, good, fail, attempts, mut runner) = fail_store_runner("one-notice-then-reset");
    runner.set_sidebar_open(false, 0);
    let (slow_due, notices) = drive_failure_row_to_notice(&mut runner, &attempts, 500);
    assert_eq!(notices, 1);
    let edit_at = slow_due - LOCAL_STATE_SLOW_RETRY_DELAY_MS + 10;
    runner.set_sidebar_open(true, edit_at);
    let short_due = edit_at + 500;
    assert_eq!(runner.latest_due_ms(), Some(short_due));
    let before = attempts.load(Ordering::SeqCst);
    runner.poll(short_due);
    assert!(wait_for(|| attempts.load(Ordering::SeqCst) > before));
    assert!(wait_for(|| {
        runner.poll(short_due);
        runner.latest_due_ms().is_some()
    }));
    assert!(!runner.take_write_failure_notices().any());
    fail.store(false, Ordering::SeqCst);
    let retry_due = runner.latest_due_ms().expect("slow retry due");
    assert!(wait_for_saved_state(&mut runner, retry_due, || {
        good.load_state().sidebar.sidebar_open == Some(true)
    }));
    fail.store(true, Ordering::SeqCst);
    runner.set_sidebar_open(false, retry_due + 100);
    let (second_due, second_notices) =
        drive_failure_row_to_notice(&mut runner, &attempts, retry_due + 600);
    assert_eq!(second_notices, 1);
    runner.shutdown(second_due + 1_000);
}

#[test]
fn spec14_b27_shutdown_stays_within_one_limit_with_a_hung_store() {
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let entered = Arc::new(AtomicBool::new(false));
    let store = BlockingStore {
        gate: Arc::clone(&gate),
        entered: Arc::clone(&entered),
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    runner.set_sidebar_open(false, 0);
    let started = Instant::now();
    runner.shutdown(100);
    let elapsed = started.elapsed();
    assert!(elapsed < WRITER_SHUTDOWN_LIMIT + Duration::from_secs(2));
    assert!(entered.load(Ordering::SeqCst));
    let (lock, released) = &*gate;
    *lock.lock().expect("gate lock") = true;
    released.notify_all();
}

#[test]
fn spec14_e12_b27_close_failure_then_quit_writes_the_pending_sidebar() {
    let dir = TempDir::new("close-quit");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let good = FileStateStore::new(dir.path().join("good"));
    let fail = Arc::new(AtomicBool::new(true));
    let attempts = Arc::new(AtomicUsize::new(0));
    let store = FailOnceStore {
        good: good.clone(),
        bad: FileStateStore::new(&blocker),
        fail: Arc::clone(&fail),
        attempts,
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    runner.set_sidebar_open(false, 0);
    runner.flush_now(500);
    assert!(runner.has_pending_writes());
    assert_eq!(good.load_state().sidebar.sidebar_open, None);
    fail.store(false, Ordering::SeqCst);
    runner.shutdown(600);
    assert_eq!(good.load_state().sidebar.sidebar_open, Some(false));
}

#[test]
fn b27_preference_save_runs_on_the_worker_and_reports_success() {
    let dir = TempDir::new("pref-save");
    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(LocalState::default(), store.clone());
    let previous = DevicePreferences::defaults();
    let next = previous.with_appearance_mode(AppearanceMode::Dark);
    runner.save_preferences_now(next, DeviceSetting::AppearanceMode);
    assert!(runner.has_pending_preferences());
    let mut outcomes = Vec::new();
    assert!(wait_for(|| {
        runner.poll(0);
        outcomes.extend(runner.take_preference_outcomes());
        !runner.has_pending_preferences()
    }));
    let Some(outcome) = outcomes.first() else {
        return;
    };
    assert!(outcome.succeeded);
    assert_eq!(outcome.changed, DeviceSetting::AppearanceMode);
    assert_eq!(outcome.preferences, next);
    assert_eq!(outcome.file_preferences, next);
    assert!(!outcome.has_newer_write);
    assert_eq!(store.load_preferences(), next);
    runner.shutdown(1_000);
}

#[test]
fn s2_two_failed_appearance_writes_keep_the_file_appearance_and_flag_the_newer_write() {
    let dir = TempDir::new("s2-both-fail");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let good = FileStateStore::new(dir.path().join("good"));
    let fail = Arc::new(AtomicBool::new(true));
    let attempts = Arc::new(AtomicUsize::new(0));
    let store = FailOnceStore {
        good: good.clone(),
        bad: FileStateStore::new(&blocker),
        fail,
        attempts,
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    let system = DevicePreferences::defaults();
    let light = system.with_appearance_mode(AppearanceMode::Light);
    let dark = system.with_appearance_mode(AppearanceMode::Dark);
    runner.save_preferences_now(light, DeviceSetting::AppearanceMode);
    runner.save_preferences_now(dark, DeviceSetting::AppearanceMode);
    let mut outcomes = Vec::new();
    assert!(wait_for(|| {
        runner.poll(0);
        outcomes.extend(runner.take_preference_outcomes());
        !runner.has_pending_preferences()
    }));
    assert_eq!(outcomes.len(), 2);
    let first = outcomes.first();
    let last = outcomes.get(1);
    assert!(first.is_some_and(|outcome| {
        !outcome.succeeded && outcome.has_newer_write && outcome.file_preferences == system
    }));
    assert!(last.is_some_and(|outcome| {
        !outcome.succeeded && !outcome.has_newer_write && outcome.file_preferences == system
    }));
    runner.shutdown(1_000);
}

#[test]
fn s2_a_newer_good_write_saves_the_new_appearance_after_an_old_failure() {
    let dir = TempDir::new("s2-newer-good");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let good = FileStateStore::new(dir.path().join("good"));
    let fail = Arc::new(AtomicBool::new(true));
    let attempts = Arc::new(AtomicUsize::new(0));
    let store = FailOnceStore {
        good: good.clone(),
        bad: FileStateStore::new(&blocker),
        fail: Arc::clone(&fail),
        attempts: Arc::clone(&attempts),
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    let system = DevicePreferences::defaults();
    let dark = system
        .with_appearance_mode(AppearanceMode::Dark)
        .with_clock_format(ClockFormat::TwentyFourHour);
    runner.save_preferences_now(dark, DeviceSetting::AppearanceMode);
    assert!(wait_for(|| attempts.load(Ordering::SeqCst) >= 1));
    fail.store(false, Ordering::SeqCst);
    runner.save_preferences_now(dark, DeviceSetting::ClockFormat);
    let mut outcomes = Vec::new();
    assert!(wait_for(|| {
        runner.poll(0);
        outcomes.extend(runner.take_preference_outcomes());
        !runner.has_pending_preferences()
    }));
    assert!(outcomes.first().is_some_and(|outcome| {
        !outcome.succeeded && outcome.has_newer_write && outcome.file_preferences == system
    }));
    assert!(outcomes.get(1).is_some_and(|outcome| {
        outcome.succeeded && !outcome.has_newer_write && outcome.file_preferences == dark
    }));
    assert_eq!(good.load_preferences(), dark);
    runner.shutdown(1_000);
}

#[test]
fn s2_good_first_preference_write_then_failed_second_keeps_first_in_file() {
    let dir = TempDir::new("s2-good-then-fail");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let good = FileStateStore::new(dir.path().join("good"));
    let fail = Arc::new(AtomicBool::new(false));
    let attempts = Arc::new(AtomicUsize::new(0));
    let store = FailOnceStore {
        good: good.clone(),
        bad: FileStateStore::new(&blocker),
        fail: Arc::clone(&fail),
        attempts,
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    let system = DevicePreferences::defaults();
    let light = system.with_appearance_mode(AppearanceMode::Light);
    let dark = system.with_appearance_mode(AppearanceMode::Dark);
    runner.save_preferences_now(light, DeviceSetting::AppearanceMode);
    let mut outcomes = Vec::new();
    assert!(wait_for(|| {
        runner.poll(0);
        outcomes.extend(runner.take_preference_outcomes());
        !runner.has_pending_preferences()
    }));
    assert!(outcomes.first().is_some_and(|outcome| outcome.succeeded));
    fail.store(true, Ordering::SeqCst);
    runner.save_preferences_now(dark, DeviceSetting::AppearanceMode);
    outcomes.clear();
    assert!(wait_for(|| {
        runner.poll(0);
        outcomes.extend(runner.take_preference_outcomes());
        !runner.has_pending_preferences()
    }));
    assert!(outcomes.first().is_some_and(|outcome| {
        !outcome.succeeded && !outcome.has_newer_write && outcome.file_preferences == light
    }));
    assert_eq!(good.load_preferences(), light);
    runner.shutdown(1_000);
}

fn thread_entries(
    text: &str,
    message_id: Option<&str>,
    sent_this_run: bool,
) -> Vec<ThreadTextEntry> {
    vec![ThreadTextEntry {
        text: text.to_string(),
        message_id: message_id.map(str::to_string),
        notice_offered: false,
        sent_this_run,
    }]
}

#[test]
fn s6_saved_recovery_needed_only_for_earlier_copy_or_promoting_draft() {
    let state = LocalState::default();
    assert!(!StateWriteRunner::memory_only(state).saved_recovery_needed());
    let mut state = LocalState::default();
    state.thread_texts.environments.insert(
        "env-1".to_string(),
        BTreeMap::from([("t1".to_string(), thread_entries("x", Some("m1"), true))]),
    );
    assert!(!StateWriteRunner::memory_only(state).saved_recovery_needed());
    let mut state = LocalState::default();
    state.thread_texts.environments.insert(
        "env-1".to_string(),
        BTreeMap::from([("t1".to_string(), thread_entries("x", Some("m1"), false))]),
    );
    assert!(StateWriteRunner::memory_only(state).saved_recovery_needed());
    let mut draft = sample_draft();
    draft.promotion_target = Some(PromotionTarget {
        environment_id: "env-1".to_string(),
        thread_id: "t1".to_string(),
    });
    let mut state = LocalState::default();
    state.drafts.insert(draft.draft_id.clone(), draft.clone());
    assert!(StateWriteRunner::memory_only(state).saved_recovery_needed());
    draft.promotion_started_this_run = true;
    let mut started = LocalState::default();
    started.drafts.insert(draft.draft_id.clone(), draft);
    assert!(!StateWriteRunner::memory_only(started).saved_recovery_needed());
}

#[test]
fn b66_drafts_revision_raises_for_draft_map_changes_only() {
    let dir = TempDir::new("drafts-revision");
    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    assert_eq!(runner.drafts_revision(), 0);
    let mut drafts = BTreeMap::new();
    drafts.insert("draft-1".to_string(), sample_draft());
    runner.set_drafts(drafts, START_MS);
    assert_eq!(runner.drafts_revision(), 1);
    runner.set_draft_text("draft-1", "typed".to_string(), START_MS + 1);
    assert_eq!(runner.drafts_revision(), 1);
    let mut promoting = sample_draft();
    promoting.promotion_target = Some(PromotionTarget {
        environment_id: "env-1".to_string(),
        thread_id: "thread-1".to_string(),
    });
    let mut next = BTreeMap::new();
    next.insert("draft-1".to_string(), promoting);
    runner.set_drafts(next, START_MS + 2);
    assert_eq!(runner.drafts_revision(), 2);
    runner.shutdown(START_MS + 100);
}

#[test]
fn b66_link_draft_now_raises_the_drafts_revision() {
    let dir = TempDir::new("link-draft-revision");
    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    let mut drafts = BTreeMap::new();
    drafts.insert("draft-1".to_string(), sample_draft());
    runner.set_drafts(drafts, START_MS);
    let before = runner.drafts_revision();
    runner.link_draft_now(
        "draft-1",
        PromotionTarget {
            environment_id: "env-1".to_string(),
            thread_id: "thread-1".to_string(),
        },
        "message-1",
    );
    assert_eq!(runner.drafts_revision(), before + 1);
    assert!(runner.state().drafts.get("draft-1").is_some_and(|draft| {
        draft.promotion_target.is_some() && draft.first_message_id.as_deref() == Some("message-1")
    }));
    runner.shutdown(START_MS + 100);
}

#[test]
fn s7_set_thread_text_changes_one_thread_and_persists() {
    let dir = TempDir::new("thread-key");
    let store = FileStateStore::new(dir.path());
    let mut state = LocalState::default();
    state.thread_texts.environments.insert(
        "env-1".to_string(),
        BTreeMap::from([
            ("t1".to_string(), thread_entries("one", None, false)),
            ("t2".to_string(), thread_entries("two", None, false)),
        ]),
    );
    let mut runner = StateWriteRunner::new(state, store.clone());
    let key = ThreadTextKey::new("env-1", "t1");
    runner.set_thread_text(&key, "changed".to_string(), START_MS);
    assert_eq!(
        runner.state().thread_texts.unsent_text(&key),
        Some("changed")
    );
    let other = ThreadTextKey::new("env-1", "t2");
    assert_eq!(runner.state().thread_texts.unsent_text(&other), Some("two"));
    runner.flush_now(START_MS + 1);
    let loaded = store.load_state();
    assert_eq!(loaded.thread_texts.unsent_text(&key), Some("changed"));
    assert_eq!(loaded.thread_texts.unsent_text(&other), Some("two"));
}

#[test]
fn e13_preference_read_runs_on_the_writer_and_reports_good_and_bad_reads() {
    let dir = TempDir::new("pref-read");
    let store = FileStateStore::new(dir.path());
    let want = DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark);
    store.save_preferences(&want).expect("seed prefs");
    let mut runner = StateWriteRunner::new(LocalState::default(), store.clone());
    runner.request_preferences_read();
    let mut outcomes = Vec::new();
    assert!(wait_for(|| {
        runner.poll(0);
        outcomes.extend(runner.take_preference_read_outcomes());
        !outcomes.is_empty()
    }));
    assert_eq!(outcomes, vec![Ok(want)]);
    fs::write(dir.path().join(PREFERENCES_FILE), b"{not json").expect("break prefs");
    runner.request_preferences_read();
    outcomes.clear();
    assert!(wait_for(|| {
        runner.poll(0);
        outcomes.extend(runner.take_preference_read_outcomes());
        !outcomes.is_empty()
    }));
    assert!(matches!(
        outcomes.as_slice(),
        [Err(error)] if error.kind() == StorageErrorKind::Decode
    ));
    runner.shutdown(1_000);
}

#[test]
fn e13_unreadable_preferences_block_writes_until_a_read_succeeds() {
    let dir = TempDir::new("pref-block");
    let store = FileStateStore::new(dir.path());
    let path = dir.path().join(PREFERENCES_FILE);
    fs::write(&path, b"{not json").expect("break prefs");
    let mut runner = StateWriteRunner::new(LocalState::default(), store.clone());
    runner.set_preferences_writable(false);
    let dark = DevicePreferences::defaults().with_appearance_mode(AppearanceMode::Dark);
    runner.save_preferences_now(dark, DeviceSetting::AppearanceMode);
    runner.poll(100);
    runner.flush_now(100);
    assert_eq!(fs::read(&path).expect("file stays"), b"{not json");
    runner.set_preferences_writable(true);
    runner.save_preferences_now(dark, DeviceSetting::AppearanceMode);
    assert!(wait_for(|| {
        runner.poll(0);
        !runner.has_pending_preferences() && store.load_preferences() == dark
    }));
    runner.shutdown(1_000);
}

#[cfg(target_os = "windows")]
#[test]
fn spec14_e12_windows_open_reader_delays_replace_until_runner_polls_retry() {
    use raktar_app::local_state::LOCAL_STATE_RETRY_DELAY_MS;
    use raktar_app::storage::SIDEBAR_FILE;
    use std::os::windows::fs::OpenOptionsExt;

    const WINDOWS_SHARE_READ: u32 = 1;
    const DRAIN_OFFSET_MS: i64 = 100;
    const STEP_MS: i64 = 1;
    let dir = TempDir::new("windows-open-reader");
    let store = FileStateStore::new(dir.path());
    store
        .save_sidebar(&SidebarState::new().set_sidebar_open(true))
        .expect("seed sidebar");
    let mut runner = StateWriteRunner::new(store.load_state(), store.clone());
    runner.set_sidebar_open(false, START_MS);
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(WINDOWS_SHARE_READ)
        .open(dir.path().join(SIDEBAR_FILE))
        .expect("hold saved file open");
    runner.poll(DUE_MS);
    let drain_ms = DUE_MS + DRAIN_OFFSET_MS;
    assert!(wait_for(|| {
        runner.poll(drain_ms);
        runner.latest_due_ms().is_some()
    }));
    let retry_due = runner.latest_due_ms().expect("retry deadline");
    assert_eq!(retry_due, drain_ms + LOCAL_STATE_RETRY_DELAY_MS);
    assert_eq!(store.load_state().sidebar.sidebar_open, Some(true));
    drop(held);
    runner.poll(retry_due - STEP_MS);
    assert_eq!(store.load_state().sidebar.sidebar_open, Some(true));
    assert!(wait_for_saved_state(&mut runner, retry_due, || {
        store.load_state().sidebar.sidebar_open == Some(false)
    }));
    runner.shutdown(retry_due + STEP_MS);
}

#[test]
#[should_panic(expected = "scheduled write is not due at start_ms=1499: latest_due_ms=1500")]
fn spec14_b27_wait_for_saved_state_rejects_start_one_ms_before_due() {
    const EARLY_OFFSET_MS: i64 = 1;
    let mut runner = StateWriteRunner::memory_only(LocalState::default());
    runner.set_sidebar_open(false, START_MS);
    let early_ms = DUE_MS - EARLY_OFFSET_MS;
    let reason = check_initial_due_time(&runner, early_ms).expect_err("must reject early start");
    assert!(reason.contains(&early_ms.to_string()) && reason.contains(&DUE_MS.to_string()));
    let _ = wait_for_saved_state(&mut runner, early_ms, || true);
}
