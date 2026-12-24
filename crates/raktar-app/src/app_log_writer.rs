//! Writer task and file IO for the app log files of spec 08 B56 and issue #451.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::app_log;

/// Issue #500: the panic hook waits at most this long for the writer to flush.
pub const PANIC_FLUSH_WAIT: Duration = Duration::from_millis(250);

enum LogMessage {
    Line(String),
    Flush(SyncSender<()>),
}

struct LogSink {
    queue: SyncSender<LogMessage>,
    dropped: Arc<AtomicU64>,
}

static LOG_SINK: OnceLock<LogSink> = OnceLock::new();

/// Start the per-app log file in the `logs` folder of the state home.
pub fn start_app_log(state_home: &Path) {
    let folder = app_log::log_folder(state_home);
    let (queue, receiver) = mpsc::sync_channel(app_log::MAX_PENDING_LOG_LINES);
    let dropped = Arc::new(AtomicU64::new(0));
    let sink = LogSink {
        queue,
        dropped: Arc::clone(&dropped),
    };
    if LOG_SINK.set(sink).is_err() {
        return;
    }
    let header = app_log::header_line(env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    let started_millis = now_millis();
    let pid = std::process::id();
    let spawned = std::thread::Builder::new()
        .name("app-log-writer".to_string())
        .spawn(move || run_writer(folder, header, started_millis, pid, receiver, dropped));
    if spawned.is_err() {
        // A failed writer thread leaves logging off. The app goes on.
    }
}

/// Log one app event with plain ids and names only.
/// The caller must never pass person text, prompts, file content, tool output or secrets.
pub fn log_event(event: &str, fields: &[(&str, &str)]) {
    send_app_line(app_log::format_event_line(event, fields));
}

pub(crate) fn log_server_line(line: &str) {
    send_line(line.to_string());
}

/// Install a panic hook that writes the panic place and a safe text cut.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            send_app_line(panic_log_line(info));
            wait_for_writer();
        }));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| previous(info)));
    }));
}

fn panic_log_line(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    let text = if let Some(value) = payload.downcast_ref::<&str>() {
        (*value).to_string()
    } else if let Some(value) = payload.downcast_ref::<String>() {
        value.clone()
    } else {
        String::from("unknown panic")
    };
    let location = match info.location() {
        Some(location) => format!(
            "{}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        ),
        None => String::from("unknown"),
    };
    app_log::panic_log_line(&location, &text)
}

fn send_line(line: String) {
    let Some(sink) = LOG_SINK.get() else {
        return;
    };
    queue_line(&sink.queue, &sink.dropped, line);
}

fn send_app_line(line: String) {
    let timestamp = app_log::now_timestamp_text();
    send_line(app_log::timed_line(&timestamp, &line));
}

fn wait_for_writer() {
    let Some(sink) = LOG_SINK.get() else {
        return;
    };
    if let Some(done) = request_flush(&sink.queue) {
        let _ = done.recv_timeout(PANIC_FLUSH_WAIT);
    }
}

fn request_flush(queue: &SyncSender<LogMessage>) -> Option<Receiver<()>> {
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let queued = queue.try_send(LogMessage::Flush(done_tx)).is_ok();
    queued.then_some(done_rx)
}

fn queue_line(queue: &SyncSender<LogMessage>, dropped: &AtomicU64, line: String) {
    match queue.try_send(LogMessage::Line(line)) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) => {
            dropped.fetch_add(1, Ordering::Relaxed);
        }
        Err(TrySendError::Disconnected(_)) => {}
    }
}

fn run_writer(
    folder: PathBuf,
    header: String,
    started_millis: u64,
    pid: u32,
    receiver: Receiver<LogMessage>,
    dropped: Arc<AtomicU64>,
) {
    if fs::create_dir_all(&folder).is_err() {
        return;
    }
    let mut files = match LogFiles::open(folder, header, started_millis, pid) {
        Ok(files) => files,
        Err(_) => return,
    };
    while let Ok(message) = receiver.recv() {
        match message {
            LogMessage::Line(line) => {
                let missing = dropped.swap(0, Ordering::Relaxed);
                if missing > 0
                    && files
                        .write_line(&app_log::timed_line(
                            &app_log::now_timestamp_text(),
                            &app_log::dropped_lines_line(missing),
                        ))
                        .is_err()
                {
                    return;
                }
                if files.write_line(&line).is_err() {
                    return;
                }
            }
            LogMessage::Flush(done) => {
                let _ = done.try_send(());
            }
        }
    }
}

struct LogFiles {
    folder: PathBuf,
    header: String,
    pid: u32,
    part: u32,
    file: Option<File>,
    bytes_written: u64,
    has_content: bool,
}

impl LogFiles {
    fn open(folder: PathBuf, header: String, started_millis: u64, pid: u32) -> io::Result<Self> {
        let mut files = Self {
            folder,
            header,
            pid,
            part: 0,
            file: None,
            bytes_written: 0,
            has_content: false,
        };
        files.open_part(started_millis, 0)?;
        Ok(files)
    }

    fn open_part(&mut self, created_millis: u64, part: u32) -> io::Result<()> {
        self.file = None;
        self.prune_folder()?;
        let path = self
            .folder
            .join(app_log::log_file_name(created_millis, self.pid, part));
        let mut file = File::create(path)?;
        let mut line = Vec::with_capacity(self.header.len() + 1);
        line.extend_from_slice(self.header.as_bytes());
        line.push(b'\n');
        file.write_all(&line)?;
        self.file = Some(file);
        self.part = part;
        self.bytes_written = u64::try_from(line.len()).unwrap_or(u64::MAX);
        self.has_content = false;
        Ok(())
    }

    fn prune_folder(&self) -> io::Result<()> {
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let Ok(entry) = entry else {
                continue;
            };
            if let Ok(name) = entry.file_name().into_string() {
                names.push(name);
            }
        }
        for name in app_log::oldest_log_files_to_remove(&names, app_log::MAX_LOG_FILES) {
            let _ = fs::remove_file(self.folder.join(name));
        }
        Ok(())
    }

    fn write_line(&mut self, text: &str) -> io::Result<()> {
        let cleaned = app_log::single_line(text);
        let line_bytes = u64::try_from(cleaned.len())
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        if self.has_content && app_log::needs_new_file(self.bytes_written, line_bytes) {
            self.open_part(now_millis(), self.part.wrapping_add(1))?;
        }
        let remaining = app_log::MAX_LOG_FILE_BYTES.saturating_sub(self.bytes_written);
        let fitted = app_log::fit_line_to_limit(&cleaned, remaining);
        self.append(&fitted)
    }

    fn append(&mut self, line: &str) -> io::Result<()> {
        let Some(file) = self.file.as_mut() else {
            return Ok(());
        };
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        file.write_all(&bytes)?;
        self.bytes_written = self
            .bytes_written
            .saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        self.has_content = true;
        Ok(())
    }
}

fn now_millis() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::{LogFiles, LogMessage, queue_line, request_flush, run_writer};
    use crate::app_log;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_folder(name: &str) -> PathBuf {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_millis();
        let path = std::env::temp_dir().join(format!(
            "raktar-app-log-{name}-{}-{millis}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp folder");
        path
    }

    fn latest_file(folder: &Path) -> PathBuf {
        let mut names: Vec<String> = fs::read_dir(folder)
            .expect("read logs")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .collect();
        names.sort();
        folder.join(names.pop().expect("log file"))
    }

    fn line(text: &str) -> LogMessage {
        LogMessage::Line(text.to_string())
    }

    #[test]
    fn b56_writer_writes_header_and_lines() {
        let root = temp_folder("write");
        let logs = app_log::log_folder(&root);
        let (sender, receiver) = mpsc::sync_channel(4);
        let dropped = Arc::new(AtomicU64::new(0));
        let handle = thread::spawn({
            let logs = logs.clone();
            let dropped = Arc::clone(&dropped);
            move || run_writer(logs, "header line".to_string(), 1, 42, receiver, dropped)
        });
        sender.send(line("first line")).expect("send first");
        sender.send(line("second line")).expect("send second");
        drop(sender);
        handle.join().expect("writer join");
        let text = fs::read_to_string(latest_file(&logs)).expect("read log");
        assert_eq!(text, "header line\nfirst line\nsecond line\n");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn b56_dropped_lines_precede_the_next_line() {
        let root = temp_folder("dropped");
        let logs = app_log::log_folder(&root);
        let (sender, receiver) = mpsc::sync_channel(4);
        let dropped = Arc::new(AtomicU64::new(0));
        let handle = thread::spawn({
            let logs = logs.clone();
            let dropped = Arc::clone(&dropped);
            move || run_writer(logs, "header".to_string(), 1, 7, receiver, dropped)
        });
        dropped.store(3, Ordering::Relaxed);
        sender.send(line("next")).expect("send next");
        drop(sender);
        handle.join().expect("writer join");
        let text = fs::read_to_string(latest_file(&logs)).expect("read log");
        assert!(text.contains("log dropped 3 lines"));
        assert!(text.contains("next"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn b56_full_queue_counts_missing_lines() {
        let (sender, _receiver) = mpsc::sync_channel(1);
        let dropped = AtomicU64::new(0);
        queue_line(&sender, &dropped, "one".to_string());
        queue_line(&sender, &dropped, "two".to_string());
        assert_eq!(dropped.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn b56_500_full_or_closed_queue_ends_flush_request() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let dropped = AtomicU64::new(0);
        queue_line(&sender, &dropped, "one".to_string());
        assert!(request_flush(&sender).is_none());
        drop(receiver);
        assert!(request_flush(&sender).is_none());
    }

    #[test]
    fn b56_failed_write_returns_without_panic() {
        let root = temp_folder("failed");
        let logs = app_log::log_folder(&root);
        fs::write(&logs, b"blocks the folder").expect("block logs folder");
        let (sender, receiver) = mpsc::sync_channel(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let handle = thread::spawn({
            let logs = logs.clone();
            move || run_writer(logs, "header".to_string(), 1, 9, receiver, dropped)
        });
        drop(sender);
        handle.join().expect("writer join");
        assert!(fs::read(&logs).is_ok());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn b56_open_prunes_oldest_log_file() {
        let root = temp_folder("prune");
        let logs = app_log::log_folder(&root);
        fs::create_dir_all(&logs).expect("create logs");
        let names: Vec<String> = (0..app_log::MAX_LOG_FILES)
            .map(|index| app_log::log_file_name(100 + index as u64, 1, 0))
            .collect();
        for name in &names {
            fs::write(logs.join(name), b"old\n").expect("write old file");
        }
        {
            let _open = LogFiles::open(logs.clone(), "header".to_string(), 10_000, 2)
                .expect("open new log file");
        }
        assert!(!logs.join(&names[0]).exists());
        let count = fs::read_dir(&logs).expect("read logs").count();
        assert_eq!(count, app_log::MAX_LOG_FILES);
        let _ = fs::remove_dir_all(root);
    }
}
