//! System web browser opener behind a replaceable function value (spec 11 B50, B52).

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;

use gpui::{App, Global};

use crate::app_log_writer::log_event;
use crate::message_text_link_lists::is_unsafe_link_char;
use crate::notices::{Notice, NoticeKind};
use crate::texts;

const HTTP_PREFIX: &str = "http:";
const HTTPS_PREFIX: &str = "https:";
const ENCODED_DOUBLE_QUOTE: &str = "%22";
const INVALID_URL_REASON: &str = "the address is not an allowed web link";
const SPAWN_FAILED_REASON: &str = "could not start the system browser";
const URL_OPEN_FAILED_EVENT: &str = "url_open_failed";
pub const URL_OPEN_FAILED_NOTICE_ID: &str = "url-open-failed";

pub fn url_open_failed_notice(reason: &str) -> Notice {
    Notice::timed(
        URL_OPEN_FAILED_NOTICE_ID,
        NoticeKind::Error,
        texts::timeline_url_open_error(reason),
    )
    .with_reason(reason)
}

#[cfg(target_os = "windows")]
const WINDOWS_OPENER_BIN: &str = "rundll32.exe";
#[cfg(target_os = "windows")]
const WINDOWS_OPENER_ENTRY: &str = "url.dll,FileProtocolHandler";
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "macos")]
const MACOS_OPENER_BIN: &str = "open";

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
const UNIX_OPENER_BIN: &str = "xdg-open";

/// Function value used to open one validated web address.
pub type UrlOpenFn = Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Replaceable browser opener so tests never start a real browser.
#[derive(Clone)]
pub struct UrlOpener {
    open: UrlOpenFn,
}

impl UrlOpener {
    pub fn system() -> Self {
        Self {
            open: Arc::new(open_with_system_browser),
        }
    }

    pub fn custom(open: UrlOpenFn) -> Self {
        Self { open }
    }

    pub fn open_url(&self, url: &str) -> Result<(), String> {
        if !is_allowed_web_url(url) {
            return Err(INVALID_URL_REASON.to_string());
        }
        (self.open)(url)
    }
}

/// App global that overrides the browser opener in tests.
#[derive(Clone)]
pub struct AppUrlOpener {
    opener: UrlOpener,
}

impl Global for AppUrlOpener {}

impl AppUrlOpener {
    pub fn new(opener: UrlOpener) -> Self {
        Self { opener }
    }

    pub fn opener(&self) -> &UrlOpener {
        &self.opener
    }
}

/// Check that one address uses `http:` or `https:` with no white space or unsafe link character.
pub fn is_allowed_web_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() != url.len() {
        return false;
    }
    if url
        .chars()
        .any(|ch| ch.is_whitespace() || is_unsafe_link_char(ch))
    {
        return false;
    }
    starts_with_ascii_case(url, HTTP_PREFIX) || starts_with_ascii_case(url, HTTPS_PREFIX)
}

/// Open one web address using the installed global opener or the system opener.
pub fn open_web_url(url: &str, cx: &App) -> Result<(), String> {
    let result = match cx.try_global::<AppUrlOpener>() {
        Some(global) => global.opener().open_url(url),
        None => UrlOpener::system().open_url(url),
    };
    if let Err(reason) = &result {
        log_event(URL_OPEN_FAILED_EVENT, &[("reason", reason.as_str())]);
    }
    result
}

fn starts_with_ascii_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn build_system_command(url: &str) -> Command {
    let safe_url = url.replace('"', ENCODED_DOUBLE_QUOTE);
    #[cfg(target_os = "windows")]
    {
        let mut command = Command::new(WINDOWS_OPENER_BIN);
        command
            .arg(WINDOWS_OPENER_ENTRY)
            .arg(&safe_url)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new(MACOS_OPENER_BIN);
        command
            .arg(&safe_url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let mut command = Command::new(UNIX_OPENER_BIN);
        command
            .arg(&safe_url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }
}

fn open_with_system_browser(url: &str) -> Result<(), String> {
    let mut command = build_system_command(url);
    command
        .spawn()
        .map(|_child| ())
        .map_err(|error| format!("{SPAWN_FAILED_REASON}: {}", error.kind()))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn b50_b52_opener_allows_http_and_https_only() {
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let recorded = Arc::clone(&seen);
        let opener = UrlOpener::custom(Arc::new(move |url| {
            recorded.lock().expect("lock").push(url.to_string());
            Ok(())
        }));

        assert!(opener.open_url("https://example.com/a?x=1").is_ok());
        assert!(opener.open_url("HTTP://example.com/b").is_ok());
        assert!(opener.open_url("javascript:alert(1)").is_err());
        assert!(opener.open_url("mailto:a@example.com").is_err());
        assert!(opener.open_url("file:///tmp/a.txt").is_err());
        assert!(opener.open_url("https://example.com/a\nb").is_err());
        assert!(opener.open_url("https://example.com/a b").is_err());
        assert!(opener.open_url("https://example.com/a\"b").is_err());
        assert!(opener.open_url("https://example.com/a<b").is_err());
        assert!(opener.open_url("https://example.com/a>b").is_err());
        assert!(opener.open_url("https://example.com/a`b").is_err());
        assert!(opener.open_url("https://evil.com/\u{200B}a").is_err());
        assert!(opener.open_url("https://evil.com/\u{FEFF}a").is_err());
        assert!(
            opener
                .open_url("https://evil.com/\u{202E}moc.efas")
                .is_err()
        );
        assert!(opener.open_url("https://evil.com/\u{2066}a").is_err());
        assert!(opener.open_url("\u{0000}https://x").is_err());
        assert!(opener.open_url("-https://example.com").is_err());
        assert!(opener.open_url("-flag").is_err());
        assert!(opener.open_url("").is_err());

        let opened = seen.lock().expect("lock").clone();
        assert_eq!(
            opened,
            vec![
                "https://example.com/a?x=1".to_string(),
                "HTTP://example.com/b".to_string(),
            ]
        );
    }

    #[test]
    fn b50_f2_r2_n1_system_command_handles_ampersand_dash_quotes_and_encoded_quote() {
        let url = "https://example.com/a&b=1";
        let command = build_system_command(url);
        let program = command.get_program().to_string_lossy().into_owned();
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(!program.eq_ignore_ascii_case("cmd"));
        assert!(!program.eq_ignore_ascii_case("cmd.exe"));
        assert!(!program.eq_ignore_ascii_case("sh"));
        assert!(!program.eq_ignore_ascii_case("powershell"));
        assert_eq!(args.last().map(String::as_str), Some(url));

        assert!(!is_allowed_web_url("-https://example.com"));
        assert!(!is_allowed_web_url("https://example.com/a\"b"));
        assert!(!is_allowed_web_url("https://example.com/a<b"));
        assert!(!is_allowed_web_url("https://example.com/a>b"));
        assert!(!is_allowed_web_url("https://example.com/a`b"));
        let quoted_command = build_system_command("https://example.com/a\"b");
        let quoted_args: Vec<String> = quoted_command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            quoted_args.last().map(String::as_str),
            Some("https://example.com/a%22b")
        );

        let pre_encoded = "https://example.com/a%22b";
        assert!(is_allowed_web_url(pre_encoded));
        let pre_encoded_cmd = build_system_command(pre_encoded);
        let pre_encoded_args: Vec<String> = pre_encoded_cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            pre_encoded_args.last().map(String::as_str),
            Some(pre_encoded)
        );
    }
}
