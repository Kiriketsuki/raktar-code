//! Real X11 held-key proof cases for issue #624.

use std::thread;
use std::time::{Duration, Instant};

use crate::driver::{ProofTrace, StoreCounts, TraceLine, X11Driver};

const PURE_HOLD_MS: u64 = 1200;
const BEFORE_TAB_HOLD_MS: u64 = 900;
const SHORT_HOLD_MS: u64 = 150;
const AFTER_TAB_HOLD_MS: u64 = 900;
const SETTLE_MS: u64 = 500;
const TAB_SETTLE_MS: u64 = 90;
const MAX_TAB_STEPS: usize = 50;
const APPROVAL_WAIT_SECONDS: u64 = 25;
const POLL_MS: u64 = 100;
const APPROVAL_HOLDBACK_CLEAR_MS: u64 = 1800;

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

pub(crate) fn run_case_0_pure_hold(
    x11: &X11Driver,
    win_id: &str,
    trace: &mut ProofTrace,
    report: &mut ProofReport,
) -> Result<(), String> {
    report.note("=== CASE 0: Pure 1200 ms held Space in composer ===");
    x11.activate_window(win_id)?;
    focus_tag(x11, trace, "composer")?;
    trace.refresh()?;
    let start = trace.offset();

    x11.keydown("space")?;
    thread::sleep(Duration::from_millis(PURE_HOLD_MS));
    x11.keyup("space")?;
    thread::sleep(Duration::from_millis(SETTLE_MS));

    trace.refresh()?;
    summarize_key_stream("space", trace.lines_since(start), report);

    x11.key("ctrl+a")?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    x11.key("BackSpace")?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    Ok(())
}

pub(crate) fn trigger_approval_turn(
    x11: &X11Driver,
    win_id: &str,
    trace: &mut ProofTrace,
    store: &StoreCounts,
    word: &str,
    report: &mut ProofReport,
) -> Result<(), String> {
    let before = store.snapshot()?;
    x11.activate_window(win_id)?;
    if before.runs_created == 0 {
        select_ask_first_mode(x11, trace, report)?;
    }
    focus_tag(x11, trace, "composer")?;
    x11.type_text(word)?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    x11.key("Return")?;

    let deadline = Instant::now() + Duration::from_secs(APPROVAL_WAIT_SECONDS);
    let mut pending_seen = false;
    while Instant::now() < deadline {
        let snap = store.snapshot()?;
        if snap.approvals_pending > before.approvals_pending {
            pending_seen = true;
            break;
        }
        thread::sleep(Duration::from_millis(POLL_MS));
    }
    if !pending_seen {
        let snap = store.snapshot().unwrap_or_default();
        return Err(format!(
            "timed out waiting for pending approval on {word} (pending={}, ended={}, runs={})",
            snap.approvals_pending, snap.approvals_ended, snap.runs_created
        ));
    }
    thread::sleep(Duration::from_millis(APPROVAL_HOLDBACK_CLEAR_MS));
    let tag_deadline = Instant::now() + Duration::from_secs(APPROVAL_WAIT_SECONDS);
    while Instant::now() < tag_deadline {
        trace.refresh()?;
        if trace.tag_focus("approve").is_some() {
            report.note(format!(
                "Approval card visible for {word} (approve_focus={:?}, decline_focus={:?}).",
                trace.tag_focus("approve"),
                trace.tag_focus("decline")
            ));
            return Ok(());
        }
        thread::sleep(Duration::from_millis(POLL_MS));
    }
    Err(format!("timed out waiting for approve focus tag on {word}"))
}

pub(crate) fn run_case_1_space_to_approve(
    x11: &X11Driver,
    win_id: &str,
    trace: &mut ProofTrace,
    store: &StoreCounts,
    report: &mut ProofReport,
) -> Result<(), String> {
    report.note("=== CASE 1a: Hold Space 900 ms before Approve, Tab to Approve, hold 900 ms ===");
    let ended_1a = run_hold_and_tab(
        x11,
        win_id,
        trace,
        store,
        "approve",
        "space",
        BEFORE_TAB_HOLD_MS,
        report,
    )?;
    if !ended_1a {
        report
            .note("=== CASE 1b: Hold Space 150 ms before Approve, Tab to Approve, hold 900 ms ===");
        let _ = run_hold_and_tab(
            x11,
            win_id,
            trace,
            store,
            "approve",
            "space",
            SHORT_HOLD_MS,
            report,
        )?;
    }
    Ok(())
}

pub(crate) fn run_case_2_long_press_approve(
    x11: &X11Driver,
    win_id: &str,
    trace: &mut ProofTrace,
    store: &StoreCounts,
    report: &mut ProofReport,
) -> Result<(), String> {
    report.note("=== CASE 2: One long 1200 ms Space press directly on Approve ===");
    let snap = store.snapshot()?;
    if snap.approvals_pending <= snap.approvals_ended {
        trigger_approval_turn(x11, win_id, trace, store, "second", report)?;
    }
    let before = store.snapshot()?;
    x11.activate_window(win_id)?;
    focus_tag(x11, trace, "approve")?;
    trace.refresh()?;
    let start = trace.offset();

    x11.keydown("space")?;
    thread::sleep(Duration::from_millis(PURE_HOLD_MS));
    trace.refresh()?;
    let mid_presses = count_event_kind(trace.lines_since(start), "approval_press");
    let mid_snap = store.snapshot()?;
    x11.keyup("space")?;
    thread::sleep(Duration::from_millis(SETTLE_MS));

    trace.refresh()?;
    let after = store.snapshot()?;
    let total_presses = count_event_kind(trace.lines_since(start), "approval_press");
    summarize_key_stream("space", trace.lines_since(start), report);
    report.note(format!(
        "approve_presses_during_hold={mid_presses} total_approve_presses={total_presses} ended_during_hold={} ended_total={} outcomes={:?}",
        mid_snap.approvals_ended.saturating_sub(before.approvals_ended),
        after.approvals_ended.saturating_sub(before.approvals_ended),
        after.ended_payloads
    ));
    Ok(())
}

pub(crate) fn run_case_3_enter_to_send(
    x11: &X11Driver,
    win_id: &str,
    trace: &mut ProofTrace,
    store: &StoreCounts,
    report: &mut ProofReport,
) -> Result<(), String> {
    open_fresh_draft_with_text(x11, win_id, trace, "alpha")?;
    report.note("=== CASE 3a: Hold Return 900 ms before Send button, Tab to Send, hold 900 ms ===");
    let _ = run_hold_and_tab(
        x11,
        win_id,
        trace,
        store,
        "send",
        "Return",
        BEFORE_TAB_HOLD_MS,
        report,
    )?;

    open_fresh_draft_with_text(x11, win_id, trace, "beta")?;
    report
        .note("=== CASE 3b: Hold Return 900 ms before Composer, Tab to Composer, hold 900 ms ===");
    let _ = run_hold_and_tab(
        x11,
        win_id,
        trace,
        store,
        "composer",
        "Return",
        BEFORE_TAB_HOLD_MS,
        report,
    )?;

    open_fresh_draft_with_text(x11, win_id, trace, "gamma")?;
    report.note("=== CASE 3c: Hold Return 1200 ms directly inside Composer ===");
    let before = store.snapshot()?;
    trace.refresh()?;
    let start = trace.offset();
    x11.keydown("Return")?;
    thread::sleep(Duration::from_millis(PURE_HOLD_MS));
    x11.keyup("Return")?;
    thread::sleep(Duration::from_millis(SETTLE_MS));
    trace.refresh()?;
    let after = store.snapshot()?;
    summarize_key_stream("enter", trace.lines_since(start), report);
    let sends = count_event_kind(trace.lines_since(start), "send_trigger");
    report.note(format!(
        "send_triggers={sends} runs_created_delta={}",
        after.runs_created.saturating_sub(before.runs_created)
    ));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_hold_and_tab(
    x11: &X11Driver,
    win_id: &str,
    trace: &mut ProofTrace,
    store: &StoreCounts,
    target_tag: &str,
    key_name: &str,
    before_tab_ms: u64,
    report: &mut ProofReport,
) -> Result<bool, String> {
    let before = store.snapshot()?;
    x11.activate_window(win_id)?;
    let target_id = focus_before_tag(x11, trace, target_tag)?;
    trace.refresh()?;
    let start = trace.offset();

    x11.keydown(key_name)?;
    thread::sleep(Duration::from_millis(before_tab_ms));
    x11.key("Tab")?;
    thread::sleep(Duration::from_millis(AFTER_TAB_HOLD_MS));
    x11.keyup(key_name)?;
    thread::sleep(Duration::from_millis(SETTLE_MS));

    trace.refresh()?;
    let after = store.snapshot()?;
    let slice = trace.lines_since(start);
    let log_key = if key_name == "Return" {
        "enter"
    } else {
        key_name
    };
    summarize_key_stream(log_key, slice, report);
    let ended_delta = after.approvals_ended.saturating_sub(before.approvals_ended);
    let runs_delta = after.runs_created.saturating_sub(before.runs_created);
    let approval_presses = count_event_kind(slice, "approval_press");
    let send_triggers = count_event_kind(slice, "send_trigger");
    let landed_on_target = slice.iter().any(|line| {
        line.fields.get("focus").and_then(|v| v.parse::<u64>().ok()) == Some(target_id)
    });
    report.note(format!(
        "target={target_tag}({target_id}) landed_on_target={landed_on_target} approval_presses={approval_presses} send_triggers={send_triggers} ended_delta={ended_delta} runs_delta={runs_delta}"
    ));
    Ok(ended_delta > 0)
}

fn select_ask_first_mode(
    x11: &X11Driver,
    trace: &mut ProofTrace,
    report: &mut ProofReport,
) -> Result<(), String> {
    focus_tag(x11, trace, "mode")?;
    x11.key("Return")?;
    thread::sleep(Duration::from_millis(SHORT_HOLD_MS));
    x11.key("Home")?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    x11.key("Return")?;
    thread::sleep(Duration::from_millis(SHORT_HOLD_MS));
    report.note("Selected Ask first permission mode on draft.");
    Ok(())
}

fn open_fresh_draft_with_text(
    x11: &X11Driver,
    win_id: &str,
    trace: &mut ProofTrace,
    text: &str,
) -> Result<(), String> {
    x11.activate_window(win_id)?;
    x11.key("ctrl+n")?;
    thread::sleep(Duration::from_millis(SETTLE_MS));
    focus_tag(x11, trace, "composer")?;
    x11.key("ctrl+a")?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    x11.key("BackSpace")?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    x11.type_text(text)?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    Ok(())
}

fn focus_tag(x11: &X11Driver, trace: &mut ProofTrace, tag: &str) -> Result<u64, String> {
    trace.refresh()?;
    let target = trace
        .tag_focus(tag)
        .ok_or_else(|| format!("missing focus tag {tag}"))?;
    if trace.current_focus() == Some(target) {
        return Ok(target);
    }
    for _ in 0..MAX_TAB_STEPS {
        x11.key("Tab")?;
        thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
        trace.refresh()?;
        if trace.current_focus() == Some(target) {
            return Ok(target);
        }
    }
    Err(format!(
        "could not reach focus tag {tag} (id={target}, last={:?})",
        trace.current_focus()
    ))
}

fn focus_before_tag(x11: &X11Driver, trace: &mut ProofTrace, tag: &str) -> Result<u64, String> {
    let target = focus_tag(x11, trace, tag)?;
    x11.key("shift+Tab")?;
    thread::sleep(Duration::from_millis(TAB_SETTLE_MS));
    trace.refresh()?;
    if trace.current_focus() == Some(target) {
        return Err(format!("Shift+Tab stayed on {tag} (id={target})"));
    }
    Ok(target)
}

fn count_event_kind(lines: &[TraceLine], kind: &str) -> usize {
    lines.iter().filter(|line| line.event == kind).count()
}

fn summarize_key_stream(key: &str, lines: &[TraceLine], report: &mut ProofReport) {
    let mut downs = 0usize;
    let mut held_true = 0usize;
    let mut ups = 0usize;
    let mut pairs_same_frame = 0usize;
    let mut pairs_diff_frame = 0usize;
    let mut last_up_frame: Option<u64> = None;

    for line in lines {
        let line_key = line.fields.get("key").map(String::as_str);
        if line.event == "key_down" && line_key == Some(key) {
            downs += 1;
            if line.fields.get("is_held").map(String::as_str) == Some("true") {
                held_true += 1;
            }
            if let Some(up_frame) = last_up_frame.take() {
                if up_frame == line.frame {
                    pairs_same_frame += 1;
                } else {
                    pairs_diff_frame += 1;
                }
            }
        } else if line.event == "key_up" && line_key == Some(key) {
            ups += 1;
            last_up_frame = Some(line.frame);
        }
    }
    report.note(format!(
        "key={key} downs={downs} is_held_true={held_true} ups={ups} up_down_same_frame={pairs_same_frame} up_down_diff_frame={pairs_diff_frame}"
    ));
    for line in lines.iter().take(30) {
        report.note(format!("  {}", line.raw));
    }
    if lines.len() > 30 {
        report.note(format!("  ... ({} total trace lines in case)", lines.len()));
    }
}
