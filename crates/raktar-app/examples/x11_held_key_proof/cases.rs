//! Real X11 held-key verification checks for issue #624.

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use crate::driver::{StoreCounts, StoreSnapshot, X11Driver, read_latest_draft};

const HOLD_MS: u64 = 1200;
const FOCUS_HOLD_PART_MS: u64 = 800;
const DRAFT_SAVE_WAIT_MS: u64 = 900;
const KEY_STEP_MS: u64 = 120;
const APPROVAL_WAIT_SECONDS: u64 = 25;
const APPROVAL_END_WAIT_SECONDS: u64 = 10;
const POLL_MS: u64 = 100;
const APPROVAL_HOLDBACK_CLEAR_MS: u64 = 1800;
const POST_RELEASE_SETTLE_MS: u64 = 500;
const MIN_REPEATED_CHARS: usize = 8;
const DRAFT_MESSAGE: &str = "hold-after-mode";
const SECOND_MESSAGE: &str = "decline-then-send";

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

pub(crate) fn check_tab_repeat_control(
    x11: &X11Driver,
    win_id: &str,
    state_home: &Path,
    tab_keycode: u32,
    report: &mut ProofReport,
) -> Result<(), String> {
    with_tab_repeat_disabled(x11, tab_keycode, || {
        x11.activate_window(win_id)?;
        // Shift+Tab x1 moves focus from empty draft composer to the control before it.
        hold_key_across_tab(x11, 1, "a", FOCUS_HOLD_PART_MS, HOLD_MS)?;
        let a_text = wait_draft_text(state_home, |t| {
            t.len() >= MIN_REPEATED_CHARS && t.chars().all(|c| c == 'a')
        })
        .map_err(|err| {
            format!(
                "Control FAIL: held 'a' across Tab (xset -r {tab_keycode}) did not deliver at least {MIN_REPEATED_CHARS} letters, so Check 4 proves nothing ({err})"
            )
        })?;
        report.note(format!(
            "Control PASS: held 'a' across Tab (xset -r {tab_keycode}) delivered {} letters in composer.",
            a_text.len()
        ));
        clear_composer(x11)
    })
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

    // Hold Return: KeyDown picks Ask first and returns focus to Composer. Repeats must not send.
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

pub(crate) fn check_held_return_on_waiting_approval(
    x11: &X11Driver,
    win_id: &str,
    store: &StoreCounts,
    report: &mut ProofReport,
) -> Result<(), String> {
    x11.activate_window(win_id)?;
    x11.key("Return")?;
    let first = wait_store(store, APPROVAL_WAIT_SECONDS, |s| s.approvals_pending >= 1)?;
    if first.runs_created != 1 || first.approvals_pending != 1 {
        return Err(format!(
            "expected 1 run and 1 pending approval before Check 3, got runs={} pending={}",
            first.runs_created, first.approvals_pending
        ));
    }
    thread::sleep(Duration::from_millis(APPROVAL_HOLDBACK_CLEAR_MS));

    x11.type_text(SECOND_MESSAGE)?;
    thread::sleep(Duration::from_millis(KEY_STEP_MS));
    hold_key(x11, "Return", HOLD_MS)?;

    let after = wait_store(store, APPROVAL_WAIT_SECONDS, |s| {
        s.approvals_ended >= 1 && s.runs_created >= 2 && s.approvals_pending >= 2
    })?;
    if after.runs_created != 2
        || after.user_messages != 2
        || after.ended_payloads != vec!["decline".to_string()]
    {
        return Err(format!(
            "expected 1 decline and 1 send on waiting approval, got runs={} msgs={} ended={:?}",
            after.runs_created, after.user_messages, after.ended_payloads
        ));
    }
    report.note(format!(
        "Check 3 PASS (store check only): 1.2 s held Return on waiting approval gave 1 decline and 1 send (runs={}, pending={}). Widget test x11_held_return_in_composer_sends_once_with_no_repeat_notices proves B36 notices.",
        after.runs_created, after.approvals_pending
    ));
    Ok(())
}

pub(crate) fn check_held_space_moved_to_approve(
    x11: &X11Driver,
    win_id: &str,
    store: &StoreCounts,
    tab_keycode: u32,
    report: &mut ProofReport,
) -> Result<(), String> {
    thread::sleep(Duration::from_millis(APPROVAL_HOLDBACK_CLEAR_MS));
    x11.activate_window(win_id)?;
    let before = store.snapshot()?;

    with_tab_repeat_disabled(x11, tab_keycode, || {
        // From Composer: Shift+Tab x3 reaches the control right before Approve.
        hold_key_across_tab(x11, 3, "space", FOCUS_HOLD_PART_MS, FOCUS_HOLD_PART_MS)?;
        thread::sleep(Duration::from_millis(POST_RELEASE_SETTLE_MS));
        Ok(())
    })?;

    let after_hold = store.snapshot()?;
    if after_hold.approvals_ended != before.approvals_ended {
        return Err(format!(
            "held Space moved onto Approve fired approval (before={}, after={})",
            before.approvals_ended, after_hold.approvals_ended
        ));
    }
    x11.key("space")?;
    let after_press = wait_store(store, APPROVAL_END_WAIT_SECONDS, |s| {
        s.approvals_ended > before.approvals_ended
    })?;
    if after_press.ended_payloads != vec!["decline".to_string(), "approve".to_string()] {
        return Err(format!(
            "expected fresh Space press on Approve to approve, got outcomes={:?}",
            after_press.ended_payloads
        ));
    }
    report.note(format!(
        "Check 4 PASS: held Space moved onto Approve with Tab repeat off (xset -r {tab_keycode}) gave 0 approvals, and a fresh Space approved once."
    ));
    Ok(())
}

fn hold_key_across_tab(
    x11: &X11Driver,
    shift_tabs: usize,
    key: &str,
    before_ms: u64,
    after_ms: u64,
) -> Result<(), String> {
    for _ in 0..shift_tabs {
        x11.key("shift+Tab")?;
        thread::sleep(Duration::from_millis(KEY_STEP_MS));
    }
    x11.keydown(key)?;
    thread::sleep(Duration::from_millis(before_ms));
    x11.key("Tab")?;
    thread::sleep(Duration::from_millis(after_ms));
    x11.keyup(key)?;
    thread::sleep(Duration::from_millis(KEY_STEP_MS));
    Ok(())
}

fn with_tab_repeat_disabled<F>(x11: &X11Driver, tab_keycode: u32, body: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String>,
{
    x11.set_key_repeat(tab_keycode, false)?;
    let body_res = body();
    let restore_res = x11.set_key_repeat(tab_keycode, true);
    body_res?;
    restore_res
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

fn wait_store<F>(store: &StoreCounts, secs: u64, predicate: F) -> Result<StoreSnapshot, String>
where
    F: Fn(&StoreSnapshot) -> bool,
{
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut last = store.snapshot()?;
    while Instant::now() < deadline {
        last = store.snapshot()?;
        if predicate(&last) {
            return Ok(last);
        }
        thread::sleep(Duration::from_millis(POLL_MS));
    }
    Err(format!(
        "timed out waiting for store state (runs={}, pending={}, ended={}, msgs={})",
        last.runs_created, last.approvals_pending, last.approvals_ended, last.user_messages
    ))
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
