//! Real X11 held-key verification checks for issue #624.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use crate::driver::{StoreCounts, X11Driver, read_latest_draft};

const HOLD_MS: u64 = 1200;
const DRAFT_SAVE_WAIT_MS: u64 = 900;
const KEY_STEP_MS: u64 = 120;
const APPROVAL_WAIT_SECONDS: u64 = 25;
const APPROVAL_END_WAIT_SECONDS: u64 = 10;
const POLL_MS: u64 = 100;
const APPROVAL_HOLDBACK_CLEAR_MS: u64 = 1800;
const MIN_REPEATED_CHARS: usize = 8;
const DRAFT_MESSAGE: &str = "hold-after-mode";

pub(crate) struct ProofReport {
    lines: Vec<String>,
}

impl ProofReport {
    pub(crate) fn new() -> Self {
        Self { lines: Vec::new() }
    }

    pub(crate) fn note(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }

    pub(crate) fn render(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        out
    }
}

pub(crate) fn check_held_letter_and_space_repeat(
    x11: &X11Driver,
    win_id: &str,
    state_home: &Path,
    report: &mut ProofReport,
) -> Result<(), String> {
    x11.activate_window(win_id)?;
    hold_key(x11, "a", HOLD_MS)?;
    let a_text = wait_draft_text(state_home, |t| {
        t.len() >= MIN_REPEATED_CHARS && t.chars().all(|c| c == 'a')
    })?;
    report.note(format!(
        "Check 1a PASS: 1.2 s held letter 'a' repeated {} times in composer.",
        a_text.len()
    ));
    clear_composer(x11)?;

    hold_key(x11, "space", HOLD_MS)?;
    let space_text = wait_draft_text(state_home, |t| {
        t.len() >= MIN_REPEATED_CHARS && t.chars().all(|c| c == ' ')
    })?;
    report.note(format!(
        "Check 1b PASS: 1.2 s held Space repeated {} spaces in composer.",
        space_text.len()
    ));
    clear_composer(x11)
}

pub(crate) fn check_held_after_focus_change(
    x11: &X11Driver,
    win_id: &str,
    state_home: &Path,
    store: &StoreCounts,
    report: &mut ProofReport,
) -> Result<(), String> {
    x11.activate_window(win_id)?;
    x11.type_text(DRAFT_MESSAGE)?;
    let _ = wait_draft_text(state_home, |t| t == DRAFT_MESSAGE)?;

    // From non-empty draft composer: Tab x3 reaches Mode button (Model -> Send -> Mode).
    for _ in 0..3 {
        x11.key("Tab")?;
        thread::sleep(Duration::from_millis(KEY_STEP_MS));
    }
    x11.key("Return")?;
    thread::sleep(Duration::from_millis(KEY_STEP_MS * 2));
    x11.key("Home")?;
    thread::sleep(Duration::from_millis(KEY_STEP_MS));

    // Hold Return: KeyDown picks Ask first and returns focus to Composer; repeats must not send.
    hold_key(x11, "Return", HOLD_MS)?;
    thread::sleep(Duration::from_millis(DRAFT_SAVE_WAIT_MS));

    let snap = store.snapshot()?;
    let draft = read_latest_draft(state_home)?.unwrap_or_default();
    if draft.permission_mode.as_deref() != Some("ask_first") {
        return Err(format!(
            "expected Ask first mode after Mode pick, got {:?}",
            draft.permission_mode
        ));
    }
    if snap.runs_created != 0 || draft.text != DRAFT_MESSAGE {
        return Err(format!(
            "held Return after Mode focus change sent message (runs={}, draft_text={:?})",
            snap.runs_created, draft.text
        ));
    }
    report.note(
        "Check 2 PASS: 1.2 s held Return across Mode popup -> Composer focus change did not send.",
    );
    Ok(())
}

pub(crate) fn check_held_return_gives_one_send(
    x11: &X11Driver,
    win_id: &str,
    store: &StoreCounts,
    report: &mut ProofReport,
) -> Result<(), String> {
    x11.activate_window(win_id)?;
    hold_key(x11, "Return", HOLD_MS)?;

    let deadline = Instant::now() + Duration::from_secs(APPROVAL_WAIT_SECONDS);
    let mut final_snap = store.snapshot()?;
    while Instant::now() < deadline {
        final_snap = store.snapshot()?;
        if final_snap.approvals_pending >= 1 {
            break;
        }
        thread::sleep(Duration::from_millis(POLL_MS));
    }
    if final_snap.approvals_pending != 1 || final_snap.runs_created != 1 {
        return Err(format!(
            "expected 1 run and 1 pending approval after 1.2 s held Return, got runs={} pending={} user_msgs={}",
            final_snap.runs_created, final_snap.approvals_pending, final_snap.user_messages
        ));
    }
    report.note(format!(
        "Check 3 PASS: 1.2 s held Return in composer gave 1 send (runs={}, pending_approvals={}).",
        final_snap.runs_created, final_snap.approvals_pending
    ));
    Ok(())
}

pub(crate) fn check_held_space_on_approve_gives_one_approval(
    x11: &X11Driver,
    win_id: &str,
    store: &StoreCounts,
    report: &mut ProofReport,
) -> Result<(), String> {
    // Wait for B28 holdback so the approval card and Approve button are visible.
    thread::sleep(Duration::from_millis(APPROVAL_HOLDBACK_CLEAR_MS));
    x11.activate_window(win_id)?;

    // From Composer: Shift+Tab x2 reaches Approve (Decline -> Approve).
    for _ in 0..2 {
        x11.key("shift+Tab")?;
        thread::sleep(Duration::from_millis(KEY_STEP_MS));
    }
    x11.keydown("space")?;
    thread::sleep(Duration::from_millis(HOLD_MS));
    let mid_snap = store.snapshot()?;
    x11.keyup("space")?;

    if mid_snap.approvals_ended != 0 {
        return Err(format!(
            "Approve fired during hold before KeyUp (ended_during_hold={})",
            mid_snap.approvals_ended
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(APPROVAL_END_WAIT_SECONDS);
    let mut after = store.snapshot()?;
    while Instant::now() < deadline {
        after = store.snapshot()?;
        if after.approvals_ended >= 1 {
            break;
        }
        thread::sleep(Duration::from_millis(POLL_MS));
    }
    if after.approvals_ended != 1 || after.ended_payloads != vec!["approve".to_string()] {
        return Err(format!(
            "expected 1 approve after 1.2 s Space hold on Approve, got ended={} outcomes={:?}",
            after.approvals_ended, after.ended_payloads
        ));
    }
    report.note(
        "Check 4 PASS: 1.2 s held Space on Approve gave 0 approvals during hold and 1 approve on release.",
    );
    Ok(())
}

fn hold_key(x11: &X11Driver, key: &str, duration_ms: u64) -> Result<(), String> {
    x11.keydown(key)?;
    thread::sleep(Duration::from_millis(duration_ms));
    x11.keyup(key)?;
    thread::sleep(Duration::from_millis(KEY_STEP_MS));
    Ok(())
}

fn clear_composer(x11: &X11Driver) -> Result<(), String> {
    x11.key("ctrl+a")?;
    thread::sleep(Duration::from_millis(KEY_STEP_MS));
    x11.key("BackSpace")?;
    thread::sleep(Duration::from_millis(KEY_STEP_MS));
    Ok(())
}

fn wait_draft_text<F>(state_home: &Path, predicate: F) -> Result<String, String>
where
    F: Fn(&str) -> bool,
{
    let deadline = Instant::now() + Duration::from_millis(DRAFT_SAVE_WAIT_MS * 3);
    let mut last = String::new();
    while Instant::now() < deadline {
        if let Some(draft) = read_latest_draft(state_home)? {
            if predicate(&draft.text) {
                return Ok(draft.text);
            }
            last = draft.text;
        }
        thread::sleep(Duration::from_millis(POLL_MS));
    }
    Err(format!(
        "timed out waiting for expected draft text (last={last:?})"
    ))
}
