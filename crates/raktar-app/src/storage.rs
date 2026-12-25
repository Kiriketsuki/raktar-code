use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::local_state::{
    Draft, LocalState, SavedThreadTexts, SidebarState, ThreadTextEntry, drafts_for_storage,
    prune_empty_drafts,
};
use crate::model_choice::LastModelChoice;
use crate::preferences::DevicePreferences;
use crate::window_placement::{Placement, PlacementMode, SavedPlacement};

pub const APP_FOLDER_NAME: &str = "raktar-code";
pub const SIDEBAR_FILE: &str = "sidebar.json";
pub const DRAFTS_FILE: &str = "drafts.json";
pub const THREAD_TEXTS_FILE: &str = "thread-texts.json";
pub const LAST_CHOICE_FILE: &str = "last-choice.json";
pub const PREFERENCES_FILE: &str = "device-preferences.json";
pub const WINDOW_PLACEMENT_FILE: &str = "window-placement.json";
pub const TEMP_FILE_SUFFIX: &str = ".tmp";
const REPLACE_RETRY_DELAYS_MS: [u64; 5] = [10, 20, 40, 80, 150];

#[cfg(target_os = "windows")]
const ERROR_ACCESS_DENIED: i32 = 5;
#[cfg(target_os = "windows")]
const ERROR_SHARING_VIOLATION: i32 = 32;

#[cfg(target_os = "windows")]
const WINDOWS_LOCAL_APPDATA_VAR: &str = "LOCALAPPDATA";

#[cfg(not(target_os = "windows"))]
const XDG_DATA_HOME_VAR: &str = "XDG_DATA_HOME";
#[cfg(not(target_os = "windows"))]
const HOME_VAR: &str = "HOME";
#[cfg(not(target_os = "windows"))]
const LINUX_LOCAL_SHARE: &str = ".local/share";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageErrorKind {
    NoDataFolder,
    Folder,
    Read,
    Write,
    Encode,
    Decode,
}

impl StorageErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoDataFolder => "no-data-folder",
            Self::Folder => "folder",
            Self::Read => "read",
            Self::Write => "write",
            Self::Encode => "encode",
            Self::Decode => "decode",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NoDataFolder => "app data folder is unavailable",
            Self::Folder => "app data folder could not be created",
            Self::Read => "saved state could not be read",
            Self::Write => "saved state could not be written",
            Self::Encode => "saved state could not be encoded",
            Self::Decode => "saved state could not be decoded",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageError {
    kind: StorageErrorKind,
}

impl StorageError {
    pub(crate) fn new(kind: StorageErrorKind) -> Self {
        Self { kind }
    }

    pub fn kind(self) -> StorageErrorKind {
        self.kind
    }

    pub fn message(self) -> &'static str {
        self.kind.message()
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.kind.as_str(), self.kind.message())
    }
}

impl std::error::Error for StorageError {}

pub trait LocalStateStore {
    fn load_state(&self) -> LocalState;
    fn load_preferences(&self) -> DevicePreferences;
    fn read_preferences_checked(&self) -> Result<DevicePreferences, StorageError> {
        Ok(self.load_preferences())
    }
    fn load_window_placement(&self) -> Option<Placement>;
    fn load_saved_window_placement(&self) -> Option<SavedPlacement> {
        self.load_window_placement().map(|placement| {
            SavedPlacement::from_placement(placement, PlacementMode::PositionAndSize)
        })
    }
    fn save_sidebar(&self, sidebar: &SidebarState) -> Result<(), StorageError>;
    fn save_drafts(&self, drafts: &BTreeMap<String, Draft>) -> Result<(), StorageError>;
    fn save_thread_texts(&self, thread_texts: &SavedThreadTexts) -> Result<(), StorageError>;
    fn load_last_choice(&self) -> Option<LastModelChoice>;
    fn save_last_choice(&self, choice: Option<&LastModelChoice>) -> Result<(), StorageError>;
    fn save_preferences(&self, preferences: &DevicePreferences) -> Result<(), StorageError>;
    fn save_window_placement(&self, placement: &Placement) -> Result<(), StorageError>;
    fn save_saved_window_placement(&self, placement: &SavedPlacement) -> Result<(), StorageError> {
        self.save_window_placement(&placement.into_placement())
    }
}

#[derive(Debug, Clone)]
pub struct FileStateStore {
    root: PathBuf,
}

impl FileStateStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn open_default() -> Result<Self, StorageError> {
        Ok(Self::new(app_data_dir()?))
    }

    fn path(&self, file_name: &str) -> PathBuf {
        self.root.join(file_name)
    }

    pub fn preferences_path(&self) -> PathBuf {
        self.path(PREFERENCES_FILE)
    }

    fn load_sidebar(&self) -> SidebarState {
        load_default(&self.path(SIDEBAR_FILE))
    }

    fn load_drafts(&self) -> BTreeMap<String, Draft> {
        let drafts = match read_document::<BTreeMap<String, Draft>>(&self.path(DRAFTS_FILE)) {
            Ok(Some(drafts)) => drafts,
            Ok(None) | Err(_) => return BTreeMap::new(),
        };
        if !drafts_are_valid(&drafts) {
            return BTreeMap::new();
        }
        let state = prune_empty_drafts(LocalState {
            sidebar: SidebarState::default(),
            drafts,
            thread_texts: SavedThreadTexts::default(),
            last_model_choice: None,
        });
        state.drafts
    }

    fn load_last_choice(&self) -> Option<LastModelChoice> {
        match read_document::<SavedLastChoice>(&self.path(LAST_CHOICE_FILE)) {
            Ok(Some(saved)) => saved.last_model_choice,
            Ok(None) | Err(_) => None,
        }
    }

    /// Read settings with a distinct result for a missing file and a failed read.
    /// Spec 07 E13: a missing file is no error and starts with the default values.
    pub fn read_preferences_checked(&self) -> Result<DevicePreferences, StorageError> {
        match read_document::<DevicePreferences>(&self.path(PREFERENCES_FILE)) {
            Ok(Some(preferences)) => Ok(preferences),
            Ok(None) => Ok(DevicePreferences::default()),
            Err(error) => Err(error),
        }
    }

    fn load_thread_texts(&self) -> SavedThreadTexts {
        match read_document::<SavedThreadTexts>(&self.path(THREAD_TEXTS_FILE)) {
            Ok(Some(texts)) if thread_texts_are_valid(&texts) => texts,
            Ok(None) | Ok(Some(_)) | Err(_) => SavedThreadTexts::default(),
        }
    }

    fn write_document<T: Serialize>(&self, file_name: &str, value: &T) -> Result<(), StorageError> {
        fs::create_dir_all(&self.root).map_err(|_| StorageError::new(StorageErrorKind::Folder))?;
        let target = self.path(file_name);
        let temp = self.path(&format!("{file_name}{TEMP_FILE_SUFFIX}"));
        let bytes = serde_json::to_vec_pretty(value)
            .map_err(|_| StorageError::new(StorageErrorKind::Encode))?;
        write_file(&temp, &bytes)?;
        match replace_with_retry(|| fs::rename(&temp, &target), thread::sleep) {
            Ok(()) => Ok(()),
            Err(_) => {
                // The rename error is the result. Cleanup failure does not replace it.
                let _ = fs::remove_file(&temp);
                Err(StorageError::new(StorageErrorKind::Write))
            }
        }
    }
}

impl LocalStateStore for FileStateStore {
    fn load_state(&self) -> LocalState {
        let sidebar = self.load_sidebar();
        let drafts = self.load_drafts();
        let thread_texts = self.load_thread_texts();
        LocalState {
            sidebar,
            drafts,
            thread_texts,
            last_model_choice: self.load_last_choice(),
        }
    }

    fn load_preferences(&self) -> DevicePreferences {
        load_default(&self.path(PREFERENCES_FILE))
    }

    fn read_preferences_checked(&self) -> Result<DevicePreferences, StorageError> {
        FileStateStore::read_preferences_checked(self)
    }

    fn load_saved_window_placement(&self) -> Option<SavedPlacement> {
        match read_document::<SavedPlacement>(&self.path(WINDOW_PLACEMENT_FILE)) {
            Ok(Some(saved)) if saved.is_valid() => Some(saved),
            Ok(Some(_)) | Ok(None) | Err(_) => None,
        }
    }

    fn load_window_placement(&self) -> Option<Placement> {
        self.load_saved_window_placement()
            .map(SavedPlacement::into_placement)
    }

    fn save_sidebar(&self, sidebar: &SidebarState) -> Result<(), StorageError> {
        self.write_document(SIDEBAR_FILE, sidebar)
    }

    fn save_drafts(&self, drafts: &BTreeMap<String, Draft>) -> Result<(), StorageError> {
        let kept = drafts_for_storage(drafts);
        self.write_document(DRAFTS_FILE, &kept)
    }

    fn save_thread_texts(&self, thread_texts: &SavedThreadTexts) -> Result<(), StorageError> {
        self.write_document(THREAD_TEXTS_FILE, thread_texts)
    }

    fn load_last_choice(&self) -> Option<LastModelChoice> {
        FileStateStore::load_last_choice(self)
    }

    fn save_last_choice(&self, choice: Option<&LastModelChoice>) -> Result<(), StorageError> {
        let saved = SavedLastChoice {
            last_model_choice: choice.cloned(),
        };
        self.write_document(LAST_CHOICE_FILE, &saved)
    }

    fn save_preferences(&self, preferences: &DevicePreferences) -> Result<(), StorageError> {
        self.write_document(PREFERENCES_FILE, preferences)
    }

    fn save_window_placement(&self, placement: &Placement) -> Result<(), StorageError> {
        self.write_document(WINDOW_PLACEMENT_FILE, placement)
    }

    fn save_saved_window_placement(&self, placement: &SavedPlacement) -> Result<(), StorageError> {
        self.write_document(WINDOW_PLACEMENT_FILE, placement)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
struct SavedLastChoice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_model_choice: Option<LastModelChoice>,
}

pub fn app_data_dir() -> Result<PathBuf, StorageError> {
    data_folder_for(platform_data_root())
}

fn data_folder_for(root: Option<PathBuf>) -> Result<PathBuf, StorageError> {
    match root {
        Some(root) if !root.as_os_str().is_empty() => Ok(root.join(APP_FOLDER_NAME)),
        _ => Err(StorageError::new(StorageErrorKind::NoDataFolder)),
    }
}

#[cfg(target_os = "windows")]
fn platform_data_root() -> Option<PathBuf> {
    non_empty_env(WINDOWS_LOCAL_APPDATA_VAR).map(PathBuf::from)
}

#[cfg(not(target_os = "windows"))]
fn platform_data_root() -> Option<PathBuf> {
    match non_empty_env(XDG_DATA_HOME_VAR) {
        Some(xdg) => Some(PathBuf::from(xdg)),
        None => non_empty_env(HOME_VAR).map(|home| PathBuf::from(home).join(LINUX_LOCAL_SHARE)),
    }
}

fn non_empty_env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

fn load_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match read_document(path) {
        Ok(Some(value)) => value,
        Ok(None) | Err(_) => T::default(),
    }
}

fn read_document<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, StorageError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(StorageError::new(StorageErrorKind::Read)),
    };
    let value =
        serde_json::from_slice(&bytes).map_err(|_| StorageError::new(StorageErrorKind::Decode))?;
    Ok(Some(value))
}

fn drafts_are_valid(drafts: &BTreeMap<String, Draft>) -> bool {
    for (key, draft) in drafts {
        if !draft.has_required_fields() || key != &draft.draft_id {
            return false;
        }
    }
    true
}

fn thread_texts_are_valid(texts: &SavedThreadTexts) -> bool {
    texts.environments.iter().all(|(environment_id, threads)| {
        !environment_id.is_empty()
            && !threads.is_empty()
            && threads.iter().all(|(thread_id, entries)| {
                !thread_id.is_empty() && !entries.is_empty() && entries_are_valid(entries)
            })
    })
}

fn entries_are_valid(entries: &[ThreadTextEntry]) -> bool {
    let mut has_unsent = false;
    let mut message_ids = BTreeSet::new();
    for entry in entries {
        if entry.text.is_empty() {
            return false;
        }
        match &entry.message_id {
            None => {
                if has_unsent {
                    return false;
                }
                has_unsent = true;
            }
            Some(message_id) => {
                if message_id.is_empty() || !message_ids.insert(message_id.clone()) {
                    return false;
                }
            }
        }
    }
    true
}

fn is_transient_replace_error(error: &io::Error) -> bool {
    #[cfg(target_os = "windows")]
    {
        error.kind() == io::ErrorKind::PermissionDenied
            || matches!(
                error.raw_os_error(),
                Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
            )
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = error;
        false
    }
}

fn replace_with_retry<F, S>(mut replace: F, mut sleep: S) -> io::Result<()>
where
    F: FnMut() -> io::Result<()>,
    S: FnMut(Duration),
{
    let mut last_error = match replace() {
        Ok(()) => return Ok(()),
        Err(error) => error,
    };
    for delay_ms in REPLACE_RETRY_DELAYS_MS {
        if !is_transient_replace_error(&last_error) {
            return Err(last_error);
        }
        sleep(Duration::from_millis(delay_ms));
        match replace() {
            Ok(()) => return Ok(()),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let mut file =
        fs::File::create(path).map_err(|_| StorageError::new(StorageErrorKind::Write))?;
    file.write_all(bytes)
        .map_err(|_| StorageError::new(StorageErrorKind::Write))?;
    file.sync_all()
        .map_err(|_| StorageError::new(StorageErrorKind::Write))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_transient_replace_does_not_retry() {
        let mut attempts = 0_usize;
        let mut sleeps = Vec::new();
        let result = replace_with_retry(
            || {
                attempts += 1;
                Err(io::Error::new(io::ErrorKind::NotFound, "missing"))
            },
            |delay| sleeps.push(delay),
        );
        assert!(result.is_err());
        assert_eq!(attempts, 1);
        assert!(sleeps.is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn transient_replace_succeeds_after_retries() {
        let mut attempts = 0_usize;
        let mut sleeps = Vec::new();
        let result = replace_with_retry(
            || {
                attempts += 1;
                if attempts < 3 {
                    Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION))
                } else {
                    Ok(())
                }
            },
            |delay| sleeps.push(delay),
        );
        assert!(result.is_ok());
        assert_eq!(attempts, 3);
        assert_eq!(
            sleeps,
            vec![Duration::from_millis(10), Duration::from_millis(20)]
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn transient_replace_stops_at_retry_limit() {
        let mut attempts = 0_usize;
        let mut sleeps = Vec::new();
        let result = replace_with_retry(
            || {
                attempts += 1;
                Err(io::Error::from_raw_os_error(ERROR_ACCESS_DENIED))
            },
            |delay| sleeps.push(delay),
        );
        assert!(result.is_err());
        assert_eq!(attempts, REPLACE_RETRY_DELAYS_MS.len() + 1);
        let expected: Vec<Duration> = REPLACE_RETRY_DELAYS_MS
            .into_iter()
            .map(Duration::from_millis)
            .collect();
        assert_eq!(sleeps, expected);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_error_codes_match_transient_errors() {
        assert!(is_transient_replace_error(&io::Error::from_raw_os_error(
            ERROR_ACCESS_DENIED
        )));
        assert!(is_transient_replace_error(&io::Error::from_raw_os_error(
            ERROR_SHARING_VIOLATION
        )));
        assert!(is_transient_replace_error(&io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied"
        )));
        assert!(!is_transient_replace_error(&io::Error::new(
            io::ErrorKind::NotFound,
            "missing"
        )));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn non_windows_permission_denied_is_not_transient() {
        assert!(!is_transient_replace_error(&io::Error::new(
            io::ErrorKind::PermissionDenied,
            "denied"
        )));
    }

    struct TempFolder(PathBuf);

    impl TempFolder {
        fn new(name: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "raktar-storage-{name}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp folder");
            Self(path)
        }
    }

    impl Drop for TempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn loads_frozen_v0_1_0_window_placement_bytes() {
        let dir = TempFolder::new("v0-1-0-placement");
        let frozen_v0_1_0 = r#"{"x":90,"y":10,"width":1260,"height":790,"maximized":false}"#;
        fs::write(dir.0.join(WINDOW_PLACEMENT_FILE), frozen_v0_1_0).expect("write v0.1.0 file");
        let store = FileStateStore::new(&dir.0);
        assert_eq!(
            store.load_saved_window_placement(),
            Some(SavedPlacement {
                x: Some(90),
                y: Some(10),
                width: 1260,
                height: 790,
                maximized: false,
            })
        );
        assert_eq!(
            store.load_window_placement(),
            Some(Placement {
                x: 90,
                y: 10,
                width: 1260,
                height: 790,
                maximized: false,
            })
        );
    }

    #[test]
    fn saves_and_loads_size_only_window_placement_without_coordinates() {
        let dir = TempFolder::new("size-only-placement");
        let store = FileStateStore::new(&dir.0);
        let saved = SavedPlacement::from_placement(
            Placement {
                x: 90,
                y: 10,
                width: 1260,
                height: 790,
                maximized: true,
            },
            PlacementMode::SizeOnly,
        );
        store
            .save_saved_window_placement(&saved)
            .expect("save size-only placement");
        let raw =
            fs::read_to_string(dir.0.join(WINDOW_PLACEMENT_FILE)).expect("read placement file");
        assert!(!raw.contains("\"x\""));
        assert!(!raw.contains("\"y\""));
        assert_eq!(store.load_saved_window_placement(), Some(saved));
        assert_eq!(
            store.load_window_placement(),
            Some(Placement {
                x: 0,
                y: 0,
                width: 1260,
                height: 790,
                maximized: true,
            })
        );
    }

    #[test]
    fn rejects_invalid_half_position_window_placement_file() {
        let dir = TempFolder::new("half-position-placement");
        let only_x = r#"{"x":90,"width":1260,"height":790,"maximized":false}"#;
        fs::write(dir.0.join(WINDOW_PLACEMENT_FILE), only_x).expect("write half placement file");
        let store = FileStateStore::new(&dir.0);
        assert_eq!(store.load_saved_window_placement(), None);
        assert_eq!(store.load_window_placement(), None);
    }
}
