//! Diagnostic key and focus trace for the real X11 held-key proof.
//! Active only when the proof log environment variable is set.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use gpui::{App, FocusHandle, KeyDownEvent, KeyUpEvent, Modifiers, Window};
use raktar_client::ApprovalDecision;

const PROOF_LOG_ENV: &str = "RAKTAR_X11_KEY_PROOF_LOG";

struct ProofWriter {
    start: Instant,
    file: File,
}

static PROOF_WRITER: OnceLock<Option<Mutex<ProofWriter>>> = OnceLock::new();
static FRAME_COUNT: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static FOCUS_STATE: RefCell<FocusRegistry> = RefCell::new(FocusRegistry::default());
}

#[derive(Default)]
struct FocusRegistry {
    handles: Vec<FocusHandle>,
    tags: BTreeMap<&'static str, u64>,
    last_focused: Option<u64>,
}

impl FocusRegistry {
    fn id_for(&mut self, handle: &FocusHandle) -> u64 {
        if let Some(index) = self.handles.iter().position(|item| item == handle) {
            return (index + 1) as u64;
        }
        self.handles.push(handle.clone());
        self.handles.len() as u64
    }
}

fn writer() -> Option<&'static Mutex<ProofWriter>> {
    PROOF_WRITER
        .get_or_init(|| {
            let path = std::env::var_os(PROOF_LOG_ENV)?;
            if path.is_empty() {
                return None;
            }
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()?;
            Some(Mutex::new(ProofWriter {
                start: Instant::now(),
                file,
            }))
        })
        .as_ref()
}

fn is_active() -> bool {
    writer().is_some()
}

fn write_line(fields: &str) {
    let Some(lock) = writer() else {
        return;
    };
    let Ok(mut guard) = lock.lock() else {
        return;
    };
    let ms = guard.start.elapsed().as_millis();
    let frame = FRAME_COUNT.load(Ordering::Relaxed);
    let _ = writeln!(guard.file, "ts_ms={ms} frame={frame} {fields}");
    let _ = guard.file.flush();
}

fn focus_id(handle: Option<FocusHandle>) -> u64 {
    let Some(handle) = handle else {
        return 0;
    };
    FOCUS_STATE.with(|state| state.borrow_mut().id_for(&handle))
}

fn modifier_bits(modifiers: Modifiers) -> u8 {
    let mut bits = 0u8;
    if modifiers.control {
        bits |= 1;
    }
    if modifiers.alt {
        bits |= 2;
    }
    if modifiers.shift {
        bits |= 4;
    }
    if modifiers.platform {
        bits |= 8;
    }
    if modifiers.function {
        bits |= 16;
    }
    bits
}

fn safe_key_name(raw: &str) -> String {
    raw.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else if ch == ' ' {
                '_'
            } else {
                '?'
            }
        })
        .collect()
}

/// Record one rendered frame and log any focus handle transition.
pub fn record_frame(window: &Window, cx: &App) {
    if !is_active() {
        return;
    }
    FRAME_COUNT.fetch_add(1, Ordering::Relaxed);
    let id = focus_id(window.focused(cx));
    let changed = FOCUS_STATE.with(|state| {
        let mut reg = state.borrow_mut();
        if reg.last_focused == Some(id) {
            false
        } else {
            reg.last_focused = Some(id);
            true
        }
    });
    if changed {
        let text = crate::text_field::any_text_field_focused(window, cx);
        write_line(&format!(
            "event=focus_change focus={id} text_focused={text}"
        ));
    }
}

/// Record a named control handle so the proof driver can find its focus id.
pub fn record_focus_tag(tag: &'static str, handle: &FocusHandle) {
    if !is_active() {
        return;
    }
    let id = FOCUS_STATE.with(|state| {
        let mut reg = state.borrow_mut();
        let id = reg.id_for(handle);
        if reg.tags.get(tag) == Some(&id) {
            return None;
        }
        reg.tags.insert(tag, id);
        Some(id)
    });
    if let Some(id) = id {
        write_line(&format!("event=focus_tag tag={tag} focus={id}"));
    }
}

/// Record one raw GPUI KeyDownEvent delivered to the window.
pub fn record_key_down(event: &KeyDownEvent, window: &Window, cx: &App) {
    if !is_active() {
        return;
    }
    let id = focus_id(window.focused(cx));
    let text = crate::text_field::any_text_field_focused(window, cx);
    let key = safe_key_name(event.keystroke.key.as_str());
    let mods = modifier_bits(event.keystroke.modifiers);
    write_line(&format!(
        "event=key_down key={key} is_held={} mods={mods} focus={id} text_focused={text}",
        event.is_held
    ));
}

/// Record one raw GPUI KeyUpEvent delivered to the window.
pub fn record_key_up(event: &KeyUpEvent, window: &Window, cx: &App) {
    if !is_active() {
        return;
    }
    let id = focus_id(window.focused(cx));
    let text = crate::text_field::any_text_field_focused(window, cx);
    let key = safe_key_name(event.keystroke.key.as_str());
    let mods = modifier_bits(event.keystroke.modifiers);
    write_line(&format!(
        "event=key_up key={key} mods={mods} focus={id} text_focused={text}"
    ));
}

/// Record one approval button activation.
pub fn record_approval_press(decision: ApprovalDecision) {
    if !is_active() {
        return;
    }
    let word = match decision {
        ApprovalDecision::Approve => "approve",
        ApprovalDecision::Decline => "decline",
    };
    write_line(&format!("event=approval_press decision={word}"));
}

/// Record one composer or Send button activation.
pub fn record_send_trigger(source: &'static str) {
    if !is_active() {
        return;
    }
    write_line(&format!("event=send_trigger source={source}"));
}
