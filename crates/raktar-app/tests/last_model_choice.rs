use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_app::local_state::LocalState;
use raktar_app::model_choice::LastModelChoice;
use raktar_app::state_writer::StateWriteRunner;
use raktar_app::storage::{FileStateStore, LAST_CHOICE_FILE, LocalStateStore};

static CASE_COUNTER: AtomicU64 = AtomicU64::new(0);
const NOW_MS: i64 = 1_000;
const DUE_MS: i64 = 1_300;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let case = CASE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-choice-{name}-{}-{case}",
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

fn saved_choice() -> LastModelChoice {
    LastModelChoice {
        provider_id: "local-acp".to_string(),
        model: Some("m2".to_string()),
    }
}

#[test]
fn spec10_b88_spec14_b26_last_choice_saves_through_the_state_writer() {
    let dir = TempDir::new("save");
    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(LocalState::default(), store.clone());
    let choice = saved_choice();
    runner.set_last_model_choice(Some(choice.clone()), NOW_MS);
    assert_eq!(runner.state().last_model_choice, Some(choice.clone()));
    runner.poll(DUE_MS - 1);
    assert!(!dir.path().join(LAST_CHOICE_FILE).exists());
    runner.flush_now(DUE_MS);
    assert_eq!(store.load_state().last_model_choice, Some(choice));
    assert!(!runner.has_pending_writes());
    runner.shutdown(DUE_MS + 1);
}

#[test]
fn spec14_b26_an_older_file_without_the_field_loads_no_choice() {
    let dir = TempDir::new("older");
    fs::write(dir.path().join(LAST_CHOICE_FILE), b"{}").expect("write old file");
    let store = FileStateStore::new(dir.path());
    assert_eq!(store.load_state().last_model_choice, None);
    let empty = TempDir::new("missing");
    let store = FileStateStore::new(empty.path());
    assert_eq!(store.load_state().last_model_choice, None);
}

#[test]
fn spec10_b88_clearing_the_last_choice_saves_no_choice() {
    let dir = TempDir::new("clear");
    let store = FileStateStore::new(dir.path());
    let mut runner = StateWriteRunner::new(LocalState::default(), store.clone());
    runner.set_last_model_choice(Some(saved_choice()), NOW_MS);
    runner.flush_now(DUE_MS);
    runner.set_last_model_choice(None, NOW_MS + 10);
    runner.flush_now(DUE_MS + 20);
    assert_eq!(store.load_state().last_model_choice, None);
}
