//! Pure X11 held-key detection rule (no GPUI types, injectable clock).

use std::collections::BTreeMap;

/// Max ms between KeyUp and next KeyDown of one key on X11 that still counts
/// as a split-poll auto-repeat (matches the 20 ms GPUI X11 repeat filter).
pub const SPLIT_REPEAT_MAX_MS: u64 = 20;

/// Max ms since the last KeyDown of one key before the entry counts as stale.
/// X11 initial repeat delay is 500 to 660 ms and users can set it higher.
/// An older entry heals a lost KeyUp or mismatched key name on release.
pub const REPEAT_MAX_GAP_MS: u64 = 1500;

/// Map a key name to one stable identity for lowercase and space aliases.
pub fn canonical_key(raw: &str) -> String {
    if raw == " " {
        return "space".to_string();
    }
    raw.to_lowercase()
}

fn within_window(now_ms: u64, then_ms: u64, max_ms: u64) -> bool {
    now_ms.checked_sub(then_ms).is_some_and(|gap| gap <= max_ms)
}

/// App-wide key state for X11 auto-repeat detection.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct X11HeldKeyRule {
    down_keys: BTreeMap<String, u64>,
    recent_ups: BTreeMap<String, u64>,
}

impl X11HeldKeyRule {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_key_down(&mut self, key: &str, platform_is_held: bool, now_ms: u64) -> bool {
        let id = canonical_key(key);
        self.prune(now_ms);
        let already_down = self
            .down_keys
            .get(&id)
            .is_some_and(|&prev| within_window(now_ms, prev, REPEAT_MAX_GAP_MS));
        let split_repeat = self
            .recent_ups
            .remove(&id)
            .is_some_and(|up| within_window(now_ms, up, SPLIT_REPEAT_MAX_MS));
        self.down_keys.insert(id, now_ms);
        platform_is_held || already_down || split_repeat
    }

    pub fn on_key_up(&mut self, key: &str, now_ms: u64) {
        let id = canonical_key(key);
        self.down_keys.remove(&id);
        self.recent_ups.insert(id, now_ms);
        self.prune(now_ms);
    }

    fn prune(&mut self, now_ms: u64) {
        self.down_keys
            .retain(|_, down| within_window(now_ms, *down, REPEAT_MAX_GAP_MS));
        self.recent_ups
            .retain(|_, up| within_window(now_ms, *up, SPLIT_REPEAT_MAX_MS));
    }
}
