//! Pure X11 held-key detection rule (no GPUI types, injectable clock).

use std::collections::{BTreeMap, BTreeSet};

/// Max ms between KeyUp and next KeyDown of one key on X11 that still counts
/// as a split-poll auto-repeat (matches the 20 ms GPUI X11 repeat filter).
pub const SPLIT_REPEAT_MAX_MS: u64 = 20;

const SHIFTED_SYMBOL_PAIRS: &str = "!1@2#3$4%5^6&7*8(9)0_-+={[}]|\\:;\"'<,>.?/~`";

/// Map a key name to one stable identity across Shift changes (`a`/`A`, `1`/`!`).
pub fn canonical_key(raw: &str) -> String {
    if raw == " " {
        return "space".to_string();
    }
    if let [b] = raw.as_bytes() {
        for &[shifted, base] in SHIFTED_SYMBOL_PAIRS.as_bytes().as_chunks::<2>().0 {
            if shifted == *b {
                return char::from(base).to_string();
            }
        }
    }
    raw.to_lowercase()
}

fn within_split_window(now_ms: u64, up_ms: u64) -> bool {
    now_ms
        .checked_sub(up_ms)
        .is_some_and(|gap| gap <= SPLIT_REPEAT_MAX_MS)
}

/// Per-window key state for X11 auto-repeat detection.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct X11HeldKeyRule {
    down_keys: BTreeSet<String>,
    recent_ups: BTreeMap<String, u64>,
}

impl X11HeldKeyRule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_key_down(&mut self, key: &str, platform_is_held: bool, now_ms: u64) -> bool {
        let id = canonical_key(key);
        self.recent_ups
            .retain(|_, up| within_split_window(now_ms, *up));
        let already_down = self.down_keys.contains(&id);
        let split_repeat = self
            .recent_ups
            .remove(&id)
            .is_some_and(|up| within_split_window(now_ms, up));
        self.down_keys.insert(id);
        platform_is_held || already_down || split_repeat
    }

    pub fn on_key_up(&mut self, key: &str, now_ms: u64) {
        let id = canonical_key(key);
        self.down_keys.remove(&id);
        self.recent_ups.insert(id, now_ms);
        self.recent_ups
            .retain(|_, up| within_split_window(now_ms, *up));
    }

    pub fn on_window_blur(&mut self) {
        self.down_keys.clear();
        self.recent_ups.clear();
    }
}
