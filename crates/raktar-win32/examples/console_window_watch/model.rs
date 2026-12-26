//! Pure tracker, log codec and self-test verdict for the Windows console window listener.

#[cfg(any(windows, test))]
use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[cfg(any(windows, test))]
pub const CONSOLE_CLASS_NAME: &str = "ConsoleWindowClass";
#[cfg(any(windows, test))]
pub const TERMINAL_CLASS_NAME: &str = "CASCADIA_HOSTING_WINDOW_CLASS";
#[cfg(any(windows, test))]
pub const EVENT_CREATE_VISIBLE: &str = "create_visible";
#[cfg(any(windows, test))]
pub const EVENT_SHOW: &str = "show";
const SIGHTINGS_COUNT_PREFIX: &str = "console_sightings=";
const EXPECTED_SELF_TEST_EXIT_CODE: i32 = 1;

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleMeta {
    pub pid: u32,
    pub class_name: String,
    pub title: String,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleConsole {
    pub hwnd: u64,
    pub meta: ConsoleMeta,
}

#[cfg(any(windows, test))]
impl VisibleConsole {
    pub fn format_line(&self) -> String {
        let clean_class = sanitize_field(&self.meta.class_name);
        let clean_title = sanitize_field(&self.meta.title);
        format!(
            "hwnd={} pid={} class={clean_class} title={clean_title}",
            format_handle(self.hwnd),
            self.meta.pid
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleSighting {
    pub event: String,
    pub hwnd: u64,
    pub pid: u32,
    pub class_name: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfTestVerdict {
    pub sightings_count: usize,
    pub first: ConsoleSighting,
}

impl ConsoleSighting {
    pub fn format_line(&self) -> String {
        let clean_title = sanitize_field(&self.title);
        let clean_class = sanitize_field(&self.class_name);
        let clean_event = sanitize_field(&self.event);
        format!(
            "event={clean_event} hwnd={} pid={} class={clean_class} title={clean_title}",
            format_handle(self.hwnd),
            self.pid
        )
    }

    pub fn parse_line(line: &str) -> Option<Self> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        let (head, title) = trimmed.split_once(" title=")?;
        let mut event = None;
        let mut hwnd = None;
        let mut pid = None;
        let mut class_name = None;
        for token in head.split_whitespace() {
            if let Some(value) = token.strip_prefix("event=") {
                event = Some(value.to_string());
            } else if let Some(value) = token.strip_prefix("hwnd=") {
                hwnd = parse_handle(value).ok();
            } else if let Some(value) = token.strip_prefix("pid=") {
                pid = value.parse::<u32>().ok();
            } else if let Some(value) = token.strip_prefix("class=") {
                class_name = Some(value.to_string());
            }
        }
        Some(Self {
            event: event?,
            hwnd: hwnd?,
            pid: pid?,
            class_name: class_name?,
            title: title.to_string(),
        })
    }
}

#[cfg(any(windows, test))]
pub fn is_console_class(class_name: &str) -> bool {
    class_name == CONSOLE_CLASS_NAME || class_name == TERMINAL_CLASS_NAME
}

pub fn format_handle(hwnd: u64) -> String {
    format!("0x{hwnd:x}")
}

pub fn parse_handle(text: &str) -> Result<u64, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty window handle".to_string());
    }
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).map_err(|_| format!("invalid hex handle: {trimmed}"))
    } else {
        trimmed
            .parse::<u64>()
            .map_err(|_| format!("invalid handle: {trimmed}"))
    }
}

pub fn parse_handle_list(text: &str) -> Result<BTreeSet<u64>, String> {
    let mut handles = BTreeSet::new();
    for line in text.lines() {
        for part in line.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            handles.insert(parse_handle(trimmed)?);
        }
    }
    Ok(handles)
}

pub fn sanitize_field(text: &str) -> String {
    text.replace(['\r', '\n', '\t'], " ").trim().to_string()
}

#[cfg(any(windows, test))]
pub struct WatcherTracker {
    baseline: BTreeSet<u64>,
    known_consoles: BTreeMap<u64, ConsoleMeta>,
    seen_handles: BTreeSet<u64>,
    sightings: Vec<ConsoleSighting>,
}

#[cfg(any(windows, test))]
impl WatcherTracker {
    pub fn new(baseline: BTreeSet<u64>) -> Self {
        Self {
            baseline,
            known_consoles: BTreeMap::new(),
            seen_handles: BTreeSet::new(),
            sightings: Vec::new(),
        }
    }

    #[cfg(test)]
    pub fn baseline_count(&self) -> usize {
        self.baseline.len()
    }

    pub fn on_create(
        &mut self,
        hwnd: u64,
        is_visible: bool,
        meta: ConsoleMeta,
    ) -> Option<ConsoleSighting> {
        if !is_console_class(&meta.class_name) {
            return None;
        }
        // Cache console metadata at creation so a fast show and close still resolves its class.
        self.known_consoles.insert(hwnd, meta.clone());
        if !is_visible {
            return None;
        }
        self.record_if_new(hwnd, EVENT_CREATE_VISIBLE, meta)
    }

    pub fn on_show(
        &mut self,
        hwnd: u64,
        live_meta: Option<ConsoleMeta>,
    ) -> Option<ConsoleSighting> {
        let meta = self.resolve_show_meta(hwnd, live_meta)?;
        self.record_if_new(hwnd, EVENT_SHOW, meta)
    }

    fn resolve_show_meta(
        &mut self,
        hwnd: u64,
        live_meta: Option<ConsoleMeta>,
    ) -> Option<ConsoleMeta> {
        if let Some(meta) = live_meta {
            if is_console_class(&meta.class_name) {
                self.known_consoles.insert(hwnd, meta.clone());
                return Some(meta);
            }
            return None;
        }
        self.known_consoles.get(&hwnd).cloned()
    }

    fn record_if_new(
        &mut self,
        hwnd: u64,
        event: &str,
        meta: ConsoleMeta,
    ) -> Option<ConsoleSighting> {
        if self.baseline.contains(&hwnd) || !self.seen_handles.insert(hwnd) {
            return None;
        }
        let sighting = ConsoleSighting {
            event: event.to_string(),
            hwnd,
            pid: meta.pid,
            class_name: meta.class_name,
            title: meta.title,
        };
        self.sightings.push(sighting.clone());
        Some(sighting)
    }

    #[cfg(test)]
    pub fn sightings(&self) -> &[ConsoleSighting] {
        &self.sightings
    }
}

pub fn parse_sightings_log(text: &str) -> Result<Vec<ConsoleSighting>, String> {
    let mut sightings = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let sighting = ConsoleSighting::parse_line(trimmed)
            .ok_or_else(|| format!("malformed sighting line {}: {trimmed}", index + 1))?;
        sightings.push(sighting);
    }
    Ok(sightings)
}

pub fn filter_sightings(
    sightings: &[ConsoleSighting],
    ignored_handles: &BTreeSet<u64>,
) -> Vec<ConsoleSighting> {
    sightings
        .iter()
        .filter(|sighting| !ignored_handles.contains(&sighting.hwnd))
        .cloned()
        .collect()
}

/// Self-test passes only when check-log exits 1 with empty stderr, count >= 1 and valid event lines.
pub fn verify_self_test_result(
    exit_code: i32,
    stdout: &str,
    stderr: &str,
) -> Result<SelfTestVerdict, String> {
    if !stderr.trim().is_empty() {
        return Err(format!("check-log wrote to stderr: {}", stderr.trim()));
    }
    if exit_code != EXPECTED_SELF_TEST_EXIT_CODE {
        return Err(format!(
            "expected check-log exit code {EXPECTED_SELF_TEST_EXIT_CODE}, got {exit_code}"
        ));
    }
    let lines: Vec<&str> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let Some((header, rest)) = lines.split_first() else {
        return Err("check-log produced empty stdout".to_string());
    };
    let count = parse_sightings_count_header(header)?;
    let sightings = parse_self_test_sightings(rest, count)?;
    Ok(SelfTestVerdict {
        sightings_count: count,
        first: sightings[0].clone(),
    })
}

fn parse_sightings_count_header(header: &str) -> Result<usize, String> {
    let Some(raw) = header.strip_prefix(SIGHTINGS_COUNT_PREFIX) else {
        return Err(format!(
            "expected first line to start with {SIGHTINGS_COUNT_PREFIX}, got: {header}"
        ));
    };
    let count = raw
        .parse::<usize>()
        .map_err(|_| format!("invalid sightings count in header: {header}"))?;
    if count == 0 {
        return Err("self-test saw 0 console sightings".to_string());
    }
    Ok(count)
}

fn parse_self_test_sightings(
    lines: &[&str],
    expected_count: usize,
) -> Result<Vec<ConsoleSighting>, String> {
    let mut sightings = Vec::with_capacity(lines.len());
    for line in lines {
        let sighting = ConsoleSighting::parse_line(line)
            .ok_or_else(|| format!("invalid self-test sighting line: {line}"))?;
        sightings.push(sighting);
    }
    if sightings.len() != expected_count {
        return Err(format!(
            "header reported {expected_count} sightings but stdout held {}",
            sightings.len()
        ));
    }
    Ok(sightings)
}
