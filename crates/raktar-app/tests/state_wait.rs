//! Tests for the shared saved-state wait helpers.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use raktar_app::local_state::{
    Draft, LOCAL_STATE_RETRY_DELAY_MS, LocalState, SIDEBAR_WRITE_DELAY_MS, SavedThreadTexts,
    SidebarState,
};
use raktar_app::model_choice::LastModelChoice;
use raktar_app::preferences::DevicePreferences;
use raktar_app::state_writer::StateWriteRunner;
use raktar_app::storage::{FileStateStore, LocalStateStore, StorageError};
use raktar_app::window_placement::Placement;
use support::state_wait::wait_for_retry_schedule_at;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);
const START_MS: i64 = 1_000;
const DRAIN_OFFSET_MS: i64 = 100;
const STEP_MS: i64 = 1;
const GATE_LIMIT: Duration = Duration::from_secs(5);
const HOLD_DURATION: Duration = Duration::from_millis(100);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-state-wait-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct BlockingFailStore {
    bad: FileStateStore,
    entered: Sender<()>,
    release: Mutex<Receiver<()>>,
    released: Arc<AtomicBool>,
}

impl LocalStateStore for BlockingFailStore {
    fn load_state(&self) -> LocalState {
        LocalState::default()
    }

    fn load_preferences(&self) -> DevicePreferences {
        DevicePreferences::default()
    }

    fn load_window_placement(&self) -> Option<Placement> {
        None
    }

    fn save_sidebar(&self, sidebar: &SidebarState) -> Result<(), StorageError> {
        let _ = self.entered.send(());
        let _ = self.release.lock().expect("release lock").recv();
        self.released.store(true, Ordering::SeqCst);
        self.bad.save_sidebar(sidebar)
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

#[test]
fn spec14_e12_retry_schedule_wait_holds_until_blocked_failure_is_drained() {
    let dir = TempDir::new("blocked-failure");
    let blocker = dir.path.join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let released = Arc::new(AtomicBool::new(false));
    let helper_done = Arc::new(AtomicBool::new(false));
    let store = BlockingFailStore {
        bad: FileStateStore::new(&blocker),
        entered: entered_tx,
        release: Mutex::new(release_rx),
        released: Arc::clone(&released),
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    let due_ms = START_MS + SIDEBAR_WRITE_DELAY_MS;
    let drain_ms = due_ms + DRAIN_OFFSET_MS;
    let expected_due = drain_ms + LOCAL_STATE_RETRY_DELAY_MS;
    runner.set_sidebar_open(false, START_MS);
    runner.poll(due_ms);
    entered_rx
        .recv_timeout(GATE_LIMIT)
        .expect("worker entered blocked write");
    assert!(runner.has_pending_writes());
    let done_flag = Arc::clone(&helper_done);
    let releaser = thread::spawn(move || {
        thread::sleep(HOLD_DURATION);
        let ended_early = done_flag.load(Ordering::SeqCst);
        release_tx.send(()).expect("release blocked write");
        ended_early
    });
    assert!(wait_for_retry_schedule_at(
        &mut runner,
        drain_ms,
        expected_due
    ));
    helper_done.store(true, Ordering::SeqCst);
    assert!(released.load(Ordering::SeqCst));
    assert_eq!(runner.latest_due_ms(), Some(expected_due));
    let ended_early = releaser.join().expect("releaser thread");
    assert!(!ended_early);
    runner.shutdown(expected_due + STEP_MS);
}
