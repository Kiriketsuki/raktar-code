use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use raktar_app::local_state::{
    Draft, LocalState, PromotionTarget, SidebarState, ThreadTextKey, put_draft, set_sidebar,
};
use raktar_app::preferences::{
    AppearanceMode, ClockFormat, DevicePreferences, InterfaceLanguage, SendShortcut,
};
use raktar_app::saved_text::{
    LiveDataFacts, SaveBeforeSendError, SendSave, resolve_saved_text_on_start, save_before_send,
    set_thread_text,
};
use raktar_app::storage::{
    APP_FOLDER_NAME, DRAFTS_FILE, FileStateStore, LocalStateStore, PREFERENCES_FILE, SIDEBAR_FILE,
    TEMP_FILE_SUFFIX, THREAD_TEXTS_FILE, WINDOW_PLACEMENT_FILE, app_data_dir,
};
use raktar_app::window_placement::Placement;

const CREATED_AT_MS: i64 = 1_700_000_000_000;
const VISITED_AT_MS: i64 = 1_700_000_500_000;
const SECRET_TEXT: &str = "secret draft text that must not reach a log";
static CASE_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let case = CASE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-app-storage-{name}-{}-{case}",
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

fn bare_draft(id: &str, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: "env-1".to_string(),
        project_id: "project-1".to_string(),
        created_at_ms: CREATED_AT_MS,
        text: text.to_string(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn full_draft(id: &str, text: &str) -> Draft {
    let mut draft = bare_draft(id, text);
    draft.configured_provider = Some("provider-1".to_string());
    draft.model = Some("model-1".to_string());
    draft.permission_mode = Some("ask".to_string());
    draft.promotion_target = Some(PromotionTarget {
        environment_id: "env-1".to_string(),
        thread_id: "thread-1".to_string(),
    });
    draft
}

fn write_drafts(dir: &TempDir, drafts: &BTreeMap<String, Draft>) {
    let bytes = serde_json::to_vec(drafts).expect("encode drafts");
    fs::write(dir.path().join(DRAFTS_FILE), bytes).expect("write drafts");
}

fn saved_state() -> LocalState {
    let sidebar = SidebarState::new()
        .set_project_expanded("project-1", false)
        .set_project_expanded("project-2", true)
        .set_project_order(vec!["project-2".to_string(), "project-1".to_string()])
        .record_thread_visit("thread-1", VISITED_AT_MS)
        .set_sidebar_open(false);
    let state = set_sidebar(LocalState::default(), sidebar);
    let state = put_draft(state, full_draft("draft-1", "hello"));
    let state = put_draft(state, full_draft("draft-2", "world"));
    set_thread_text(
        state,
        &ThreadTextKey::new("env-1", "thread-1"),
        "unsent thread text",
    )
}

fn saved_preferences() -> DevicePreferences {
    DevicePreferences::defaults()
        .with_appearance_mode(AppearanceMode::Dark)
        .with_interface_language(InterfaceLanguage::English)
        .with_clock_format(ClockFormat::TwentyFourHour)
        .with_send_shortcut(SendShortcut::PrimaryModifierEnterAlways)
}

#[test]
fn saved_state_survives_a_reload_from_disk() {
    let dir = TempDir::new("reload");
    let store = FileStateStore::new(dir.path());
    let state = saved_state();
    let preferences = saved_preferences();
    store.save_sidebar(&state.sidebar).expect("save sidebar");
    store.save_drafts(&state.drafts).expect("save drafts");
    store
        .save_thread_texts(&state.thread_texts)
        .expect("save thread texts");
    store.save_preferences(&preferences).expect("save prefs");
    let reloaded = FileStateStore::new(dir.path());
    assert_eq!(reloaded.load_state(), state);
    assert_eq!(reloaded.load_preferences(), preferences);
}

#[test]
fn missing_files_load_defaults_with_no_drafts() {
    let dir = TempDir::new("missing");
    let store = FileStateStore::new(dir.path());
    assert_eq!(store.load_state(), LocalState::default());
    assert!(store.load_state().sidebar.is_sidebar_open());
    assert_eq!(store.load_preferences(), DevicePreferences::default());
}

#[test]
fn e13_checked_preferences_read_separates_missing_broken_and_unreadable() {
    let dir = TempDir::new("checked-prefs");
    let store = FileStateStore::new(dir.path());
    assert_eq!(
        store.read_preferences_checked(),
        Ok(DevicePreferences::default())
    );
    let preferences = saved_preferences();
    store.save_preferences(&preferences).expect("save prefs");
    assert_eq!(store.read_preferences_checked(), Ok(preferences));
    fs::write(dir.path().join(PREFERENCES_FILE), b"{not json").expect("write broken");
    assert_eq!(store.load_preferences(), DevicePreferences::default());
    assert!(store.read_preferences_checked().is_err());
    let unreadable = TempDir::new("checked-prefs-unreadable");
    fs::create_dir(unreadable.path().join(PREFERENCES_FILE)).expect("make unreadable");
    let unreadable_store = FileStateStore::new(unreadable.path());
    assert!(unreadable_store.read_preferences_checked().is_err());
    assert_eq!(
        unreadable_store.load_preferences(),
        DevicePreferences::default()
    );
}

#[test]
fn corrupt_files_load_defaults_with_no_drafts() {
    let dir = TempDir::new("corrupt");
    fs::write(dir.path().join(SIDEBAR_FILE), b"{not json").expect("write sidebar");
    fs::write(dir.path().join(DRAFTS_FILE), b"{not json").expect("write drafts");
    fs::write(dir.path().join(PREFERENCES_FILE), b"{not json").expect("write preferences");
    let store = FileStateStore::new(dir.path());
    assert_eq!(store.load_state(), LocalState::default());
    assert!(store.load_state().sidebar.is_sidebar_open());
    assert_eq!(store.load_preferences(), DevicePreferences::default());
}

#[test]
fn invalid_saved_drafts_are_dropped_on_load() {
    let empty = TempDir::new("empty");
    let mut drafts = BTreeMap::new();
    drafts.insert("draft-empty".to_string(), bare_draft("draft-empty", ""));
    write_drafts(&empty, &drafts);
    assert!(
        FileStateStore::new(empty.path())
            .load_state()
            .drafts
            .is_empty()
    );

    let missing_field = TempDir::new("missing-field");
    let mut bad = bare_draft("draft-1", "hello");
    bad.environment_id.clear();
    let mut drafts = BTreeMap::new();
    drafts.insert("draft-1".to_string(), bad);
    write_drafts(&missing_field, &drafts);
    assert!(
        FileStateStore::new(missing_field.path())
            .load_state()
            .drafts
            .is_empty()
    );

    let mismatch = TempDir::new("mismatch");
    let mut drafts = BTreeMap::new();
    drafts.insert("draft-key".to_string(), bare_draft("draft-other", "hello"));
    write_drafts(&mismatch, &drafts);
    assert!(
        FileStateStore::new(mismatch.path())
            .load_state()
            .drafts
            .is_empty()
    );
}

#[test]
fn a_draft_without_optional_fields_loads() {
    let dir = TempDir::new("minimal");
    let json = r#"{
        "draft-1": {
            "draft_id": "draft-1",
            "environment_id": "env-1",
            "project_id": "project-1",
            "created_at_ms": 1700000000000,
            "text": "hello"
        }
    }"#;
    fs::write(dir.path().join(DRAFTS_FILE), json).expect("write drafts");
    let state = FileStateStore::new(dir.path()).load_state();
    let loaded = state.drafts.get("draft-1").expect("loaded draft");
    assert_eq!(loaded.text, "hello");
    assert_eq!(loaded.configured_provider, None);
    assert_eq!(loaded.promotion_target, None);
    assert_eq!(loaded.first_message_id, None);
}

#[test]
fn saving_replaces_the_file_and_leaves_no_temp_file() {
    let dir = TempDir::new("atomic");
    let store = FileStateStore::new(dir.path());
    let first = SidebarState::new().set_project_expanded("project-1", false);
    let second = SidebarState::new().set_project_expanded("project-1", true);
    store.save_sidebar(&first).expect("save first");
    store.save_sidebar(&second).expect("save second");
    assert_eq!(store.load_state().sidebar, second);
    let names: Vec<String> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, vec![SIDEBAR_FILE.to_string()]);
    assert!(
        !dir.path()
            .join(format!("{SIDEBAR_FILE}{TEMP_FILE_SUFFIX}"))
            .exists()
    );
}

#[test]
fn a_failed_save_returns_an_error_without_draft_text() {
    let dir = TempDir::new("failure");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let store = FileStateStore::new(&blocker);
    let state = put_draft(LocalState::default(), bare_draft("draft-1", SECRET_TEXT));
    let error = store
        .save_drafts(&state.drafts)
        .expect_err("save must fail");
    assert!(!error.message().contains(SECRET_TEXT));
    assert!(!error.to_string().contains(SECRET_TEXT));
}

#[test]
fn a_failed_rename_removes_the_temp_file() {
    let dir = TempDir::new("rename-failure");
    fs::create_dir(dir.path().join(SIDEBAR_FILE)).expect("create blocking folder");
    let store = FileStateStore::new(dir.path());
    let sidebar = SidebarState::new().set_project_expanded("project-1", false);
    assert!(store.save_sidebar(&sidebar).is_err());
    assert!(
        !dir.path()
            .join(format!("{SIDEBAR_FILE}{TEMP_FILE_SUFFIX}"))
            .exists()
    );
}

#[test]
fn app_data_dir_uses_the_device_local_folder() {
    let expected = platform_data_root()
        .expect("platform data root")
        .join(APP_FOLDER_NAME);
    assert_eq!(app_data_dir().expect("app data dir"), expected);
}

#[test]
fn e11_missing_and_corrupt_thread_text_files_load_defaults() {
    let missing = TempDir::new("thread-texts-missing");
    let store = FileStateStore::new(missing.path());
    assert_eq!(store.load_state().thread_texts, Default::default());
    let dir = TempDir::new("thread-texts-corrupt");
    let path = dir.path().join(THREAD_TEXTS_FILE);
    fs::write(&path, b"{not json").expect("write corrupt thread texts");
    assert_eq!(
        FileStateStore::new(dir.path()).load_state().thread_texts,
        Default::default()
    );
    let two_unsent = r#"{"environments":{"env-1":{"thread-1":[{"text":"one"},{"text":"two"}]}}}"#;
    fs::write(&path, two_unsent).expect("write invalid thread texts");
    assert_eq!(
        FileStateStore::new(dir.path()).load_state().thread_texts,
        Default::default()
    );
}

#[test]
fn e11_a_corrupt_thread_text_file_keeps_sidebar_and_drafts() {
    let dir = TempDir::new("thread-texts-keeps-other-state");
    let store = FileStateStore::new(dir.path());
    let state = saved_state();
    store.save_sidebar(&state.sidebar).expect("save sidebar");
    store.save_drafts(&state.drafts).expect("save drafts");
    fs::write(dir.path().join(THREAD_TEXTS_FILE), b"{not json").expect("write corrupt");
    let loaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(loaded.sidebar, state.sidebar);
    assert_eq!(loaded.drafts, state.drafts);
    assert_eq!(loaded.thread_texts, Default::default());
}

#[test]
fn e12_b28_failed_thread_text_save_keeps_change_in_memory_without_text_in_error() {
    let dir = TempDir::new("thread-text-failure");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let store = FileStateStore::new(&blocker);
    let key = ThreadTextKey::new("env-1", "thread-1");
    let state = set_thread_text(LocalState::default(), &key, SECRET_TEXT);
    let error = store
        .save_thread_texts(&state.thread_texts)
        .expect_err("save must fail");
    assert!(!error.message().contains(SECRET_TEXT));
    assert!(!error.to_string().contains(SECRET_TEXT));
    assert_eq!(state.thread_texts.unsent_text(&key), Some(SECRET_TEXT));
}

#[test]
fn b167_save_before_send_writes_the_thread_copy_to_disk() {
    let dir = TempDir::new("save-before-send-thread");
    let store = FileStateStore::new(dir.path());
    let key = ThreadTextKey::new("env-1", "thread-1");
    let state = set_thread_text(LocalState::default(), &key, "hello");
    let next = save_before_send(
        &store,
        &state,
        SendSave::Thread {
            key: key.clone(),
            message_id: "message-1".to_string(),
            text: "hello".to_string(),
        },
    )
    .expect("thread send saved");
    let copy = next.thread_texts.entries(&key).first().expect("saved copy");
    assert!(copy.sent_this_run);
    let reloaded = FileStateStore::new(dir.path()).load_state();
    assert_eq!(reloaded.thread_texts.unsent_text(&key), None);
    assert_eq!(
        reloaded.thread_texts.send_copy(&key, "message-1"),
        Some("hello")
    );
    let facts = LiveDataFacts::live("env-1").with_thread_messages("thread-1", Vec::<String>::new());
    let (resolved, effects) = resolve_saved_text_on_start(reloaded, &facts);
    assert_eq!(resolved.thread_texts.unsent_text(&key), Some("hello"));
    assert_eq!(resolved.thread_texts.send_copy(&key, "message-1"), None);
    assert_eq!(effects.len(), 1);
}

#[test]
fn b167_save_before_send_writes_the_draft_promotion_and_id_to_disk() {
    let dir = TempDir::new("save-before-send-draft");
    let store = FileStateStore::new(dir.path());
    let state = put_draft(LocalState::default(), bare_draft("draft-1", "hello"));
    let target = PromotionTarget {
        environment_id: "env-1".to_string(),
        thread_id: "thread-new".to_string(),
    };
    save_before_send(
        &store,
        &state,
        SendSave::Draft {
            draft_id: "draft-1".to_string(),
            target: target.clone(),
            message_id: "message-1".to_string(),
        },
    )
    .expect("draft send saved");
    let reloaded = FileStateStore::new(dir.path()).load_state();
    let draft = reloaded.drafts.get("draft-1").expect("reloaded draft");
    assert_eq!(draft.text, "hello");
    assert_eq!(draft.promotion_target, Some(target));
    assert_eq!(draft.first_message_id.as_deref(), Some("message-1"));
}

#[test]
fn e12_failed_save_before_send_returns_error_without_text() {
    let dir = TempDir::new("save-before-send-failure");
    let blocker = dir.path().join("blocker");
    fs::write(&blocker, b"not a folder").expect("write blocker");
    let store = FileStateStore::new(&blocker);
    let key = ThreadTextKey::new("env-1", "thread-1");
    let state = set_thread_text(LocalState::default(), &key, SECRET_TEXT);
    let error = save_before_send(
        &store,
        &state,
        SendSave::Thread {
            key: key.clone(),
            message_id: "message-1".to_string(),
            text: SECRET_TEXT.to_string(),
        },
    )
    .expect_err("save before send must fail");
    assert!(!error.message().contains(SECRET_TEXT));
    assert!(!error.to_string().contains(SECRET_TEXT));
    assert_eq!(state.thread_texts.unsent_text(&key), Some(SECRET_TEXT));
}

#[test]
fn b167_o4_save_before_send_rejects_an_unknown_draft_without_a_write() {
    let dir = TempDir::new("save-before-send-unknown-draft");
    let store = FileStateStore::new(dir.path());
    let target = PromotionTarget {
        environment_id: "env-1".to_string(),
        thread_id: "thread-new".to_string(),
    };
    let error = save_before_send(
        &store,
        &LocalState::default(),
        SendSave::Draft {
            draft_id: "missing-draft".to_string(),
            target,
            message_id: "message-1".to_string(),
        },
    )
    .expect_err("unknown draft must fail");
    assert_eq!(error, SaveBeforeSendError::DraftNotFound);
    assert_eq!(error.tag(), "draft-not-found");
    assert!(!dir.path().join(DRAFTS_FILE).exists());
}

#[test]
fn b168_a55_reloaded_promoting_draft_resolves_from_live_data() {
    let dir = TempDir::new("promoting-draft-reload");
    let store = FileStateStore::new(dir.path());
    let state = put_draft(LocalState::default(), bare_draft("draft-1", "hello"));
    let target = PromotionTarget {
        environment_id: "env-1".to_string(),
        thread_id: "thread-new".to_string(),
    };
    save_before_send(
        &store,
        &state,
        SendSave::Draft {
            draft_id: "draft-1".to_string(),
            target,
            message_id: "message-1".to_string(),
        },
    )
    .expect("draft send saved");
    let reloaded = FileStateStore::new(dir.path()).load_state();
    let unknown = LiveDataFacts::live("env-1").with_unknown_threads(vec!["thread-new".to_string()]);
    let (saved, saved_effects) = resolve_saved_text_on_start(reloaded.clone(), &unknown);
    let draft = saved.drafts.get("draft-1").expect("draft returns to Saved");
    assert_eq!(draft.text, "hello");
    assert!(draft.promotion_target.is_none());
    assert!(saved_effects.is_empty());
    let live_threads =
        LiveDataFacts::live("env-1").with_held_threads(vec!["thread-new".to_string()]);
    let (accepted, accepted_effects) = resolve_saved_text_on_start(reloaded, &live_threads);
    assert!(accepted.drafts.is_empty());
    assert!(accepted_effects.is_empty());
}

#[test]
fn b7_b8_window_placement_round_trips_through_the_file_store() {
    let dir = TempDir::new("placement");
    let store = FileStateStore::new(dir.path());
    let record = Placement {
        x: 120,
        y: 80,
        width: 1100,
        height: 780,
        maximized: true,
    };
    store
        .save_window_placement(&record)
        .expect("save placement");
    assert_eq!(
        FileStateStore::new(dir.path()).load_window_placement(),
        Some(record)
    );
    assert!(dir.path().join(WINDOW_PLACEMENT_FILE).is_file());
}

#[test]
fn e1_missing_corrupt_or_invalid_placement_loads_none() {
    let empty = TempDir::new("placement-missing");
    assert_eq!(
        FileStateStore::new(empty.path()).load_window_placement(),
        None
    );
    let corrupt = TempDir::new("placement-corrupt");
    fs::write(corrupt.path().join(WINDOW_PLACEMENT_FILE), b"{not json")
        .expect("write corrupt placement");
    assert_eq!(
        FileStateStore::new(corrupt.path()).load_window_placement(),
        None
    );
    let invalid = TempDir::new("placement-invalid");
    fs::write(
        invalid.path().join(WINDOW_PLACEMENT_FILE),
        r#"{"x":0,"y":0,"width":399,"height":780,"maximized":false}"#,
    )
    .expect("write invalid placement");
    assert_eq!(
        FileStateStore::new(invalid.path()).load_window_placement(),
        None
    );
    let missing_field = TempDir::new("placement-missing-field");
    fs::write(
        missing_field.path().join(WINDOW_PLACEMENT_FILE),
        r#"{"x":0,"y":0,"width":800,"height":600}"#,
    )
    .expect("write incomplete placement");
    assert_eq!(
        FileStateStore::new(missing_field.path()).load_window_placement(),
        None
    );
}

#[cfg(target_os = "windows")]
fn spawn_read_lock(
    path: PathBuf,
    hold: std::time::Duration,
) -> (
    std::sync::mpsc::Receiver<()>,
    std::sync::mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    use std::os::windows::fs::OpenOptionsExt;

    const WINDOWS_SHARE_READ: u32 = 1;
    let (opened_tx, opened_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let file = fs::OpenOptions::new()
            .read(true)
            .share_mode(WINDOWS_SHARE_READ)
            .open(&path)
            .expect("open drafts read-only");
        opened_tx.send(()).expect("signal open");
        let _ = release_rx.recv_timeout(hold);
        drop(file);
    });
    (opened_rx, release_tx, handle)
}

#[cfg(target_os = "windows")]
#[test]
fn windows_save_drafts_retries_transient_lock_and_leaves_no_temp_file() {
    use std::time::Duration;

    const TRANSIENT_HOLD: Duration = Duration::from_millis(30);
    let dir = TempDir::new("windows-transient-replace");
    let store = FileStateStore::new(dir.path());
    let first = put_draft(LocalState::default(), bare_draft("draft-1", "first"));
    let second = put_draft(LocalState::default(), bare_draft("draft-1", "second"));
    store.save_drafts(&first.drafts).expect("seed drafts");

    let drafts_path = dir.path().join(DRAFTS_FILE);
    let temp_path = dir.path().join(format!("{DRAFTS_FILE}{TEMP_FILE_SUFFIX}"));
    let (opened_rx, _release_tx, holder) = spawn_read_lock(drafts_path, TRANSIENT_HOLD);
    opened_rx.recv().expect("wait for open handle");
    store
        .save_drafts(&second.drafts)
        .expect("replace succeeds after lock release");
    holder.join().expect("holder thread");
    assert_eq!(store.load_state().drafts, second.drafts);
    assert!(!temp_path.exists());
}

#[cfg(target_os = "windows")]
#[test]
fn windows_save_drafts_fails_past_retry_limit_and_keeps_old_file() {
    use std::time::Duration;

    const PERMANENT_HOLD: Duration = Duration::from_secs(30);
    let dir = TempDir::new("windows-permanent-replace");
    let store = FileStateStore::new(dir.path());
    let first = put_draft(LocalState::default(), bare_draft("draft-1", "first"));
    let second = put_draft(LocalState::default(), bare_draft("draft-1", "second"));
    store.save_drafts(&first.drafts).expect("seed drafts");

    let drafts_path = dir.path().join(DRAFTS_FILE);
    let temp_path = dir.path().join(format!("{DRAFTS_FILE}{TEMP_FILE_SUFFIX}"));
    let (opened_rx, release_tx, holder) = spawn_read_lock(drafts_path, PERMANENT_HOLD);
    opened_rx.recv().expect("wait for open handle");
    let result = store.save_drafts(&second.drafts);
    let _ = release_tx.send(());
    holder.join().expect("holder thread");
    assert!(result.is_err());
    assert!(!temp_path.exists());
    assert_eq!(store.load_state().drafts, first.drafts);
}

#[cfg(target_os = "windows")]
fn platform_data_root() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(not(target_os = "windows"))]
fn platform_data_root() -> Option<PathBuf> {
    match std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        Some(xdg) => Some(PathBuf::from(xdg)),
        None => std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(|home| PathBuf::from(home).join(".local/share")),
    }
}
