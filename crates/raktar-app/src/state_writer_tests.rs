use std::sync::mpsc;

use super::*;
use crate::preferences::DevicePreferences;
use crate::storage::StorageError;
use crate::window_placement::Placement;

struct MemoryStore {
    saved_open: Arc<Mutex<Option<bool>>>,
}

impl LocalStateStore for MemoryStore {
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
        *self.saved_open.lock().expect("saved state") = Some(sidebar.is_sidebar_open());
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

struct BlockingThreadTextStore {
    started: Sender<()>,
    release: Mutex<Receiver<()>>,
    saved: Arc<Mutex<Option<String>>>,
    key: ThreadTextKey,
}

impl LocalStateStore for BlockingThreadTextStore {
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
        Ok(())
    }

    fn save_drafts(&self, _drafts: &BTreeMap<String, Draft>) -> Result<(), StorageError> {
        Ok(())
    }

    fn save_thread_texts(&self, thread_texts: &SavedThreadTexts) -> Result<(), StorageError> {
        let _ = self.started.send(());
        let _ = self.release.lock().expect("release lock").recv();
        *self.saved.lock().expect("saved text") =
            thread_texts.unsent_text(&self.key).map(str::to_string);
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
fn t1_shutdown_writes_a_pending_change_with_an_inline_store() {
    let saved_open = Arc::new(Mutex::new(None));
    let store = MemoryStore {
        saved_open: Arc::clone(&saved_open),
    };
    let mut runner = StateWriteRunner::with_inline_store(LocalState::default(), store);
    runner.set_sidebar_open(false, 0);
    runner.shutdown(100);
    assert_eq!(*saved_open.lock().expect("saved state"), Some(false));
}

#[test]
fn s10_write_thread_texts_now_returns_without_waiting_on_slow_store() {
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let saved = Arc::new(Mutex::new(None));
    let key = ThreadTextKey::new("env-1", "t1");
    let store = BlockingThreadTextStore {
        started: started_tx,
        release: Mutex::new(release_rx),
        saved: Arc::clone(&saved),
        key: key.clone(),
    };
    let mut runner = StateWriteRunner::new(LocalState::default(), store);
    runner.set_thread_text(&key, "Unsent during decline".to_string(), 10);
    // Returns before the blocked store finishes writing.
    runner.write_thread_texts_now(10);
    assert!(
        started_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
        "writer thread should start saving right away"
    );
    assert_eq!(*saved.lock().expect("saved"), None);
    release_tx.send(()).expect("release store");
    runner.shutdown(20);
    assert_eq!(
        *saved.lock().expect("saved"),
        Some("Unsent during decline".to_string())
    );
}
