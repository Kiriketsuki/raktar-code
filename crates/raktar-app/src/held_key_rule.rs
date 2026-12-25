//! Pure per-window held-key detection rule for X11 auto-repeat events.
//! Spec 08 B26 to B28, B33, B60 and spec 12 B5, B32.

use std::collections::BTreeMap;
use std::time::Duration;

/// Compositor name reported by GPUI on Linux X11.
pub const X11_COMPOSITOR_NAME: &str = "X11";

/// Maximum gap between an X11 synthetic release and its paired repeat press.
/// Matches GPUI's own 20 ms X11 repeat filter while staying below a fast human double tap.
pub const X11_REPEAT_RELEASE_WINDOW: Duration = Duration::from_millis(20);

/// Mode used by a window to detect held key repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeldKeyMode {
    /// Trust the platform repeat flag on each key down event (Wayland, Windows, macOS).
    #[default]
    NativeFlag,
    /// Infer repeats from key down and key up pairs when X11 omits the held flag.
    X11,
}

impl HeldKeyMode {
    /// Choose the held-key mode from the active GPUI compositor name.
    pub fn from_compositor(compositor_name: &str) -> Self {
        if compositor_name == X11_COMPOSITOR_NAME {
            Self::X11
        } else {
            Self::NativeFlag
        }
    }
}

/// Decision returned for one key down event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyDownDecision {
    /// Effective held state for all listeners in this window.
    pub is_held: bool,
    /// Pending real release whose timer had already elapsed before this fresh press arrived.
    pub flush_expired_release: Option<u64>,
}

/// Decision returned for one key up event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyUpDecision {
    /// Deliver the key up event immediately.
    Pass,
    /// Hold back the key up event briefly to confirm it is not a synthetic X11 repeat release.
    Defer { id: u64, delay: Duration },
}

/// Decision returned when a deferred key up timer fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseTimerDecision {
    /// The release was cancelled by a repeat press or window reset.
    Ignore,
    /// No repeat press followed within the window, so dispatch the confirmed release.
    Dispatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingRelease {
    id: u64,
    released_at: Duration,
}

/// Pure per-window key state for inferring X11 repeats and guarding false releases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldKeyState {
    mode: HeldKeyMode,
    next_release_id: u64,
    pressed: BTreeMap<String, Duration>,
    recent_releases: BTreeMap<String, Duration>,
    pending_releases: BTreeMap<String, PendingRelease>,
}

impl HeldKeyState {
    pub fn new(mode: HeldKeyMode) -> Self {
        Self {
            mode,
            next_release_id: 0,
            pressed: BTreeMap::new(),
            recent_releases: BTreeMap::new(),
            pending_releases: BTreeMap::new(),
        }
    }

    pub const fn mode(&self) -> HeldKeyMode {
        self.mode
    }

    pub fn with_mode(self, mode: HeldKeyMode) -> Self {
        if self.mode == mode {
            return self;
        }
        Self::new(mode)
    }

    /// Process one key down event and decide whether it is a held repeat.
    pub fn on_key_down(
        mut self,
        key: &str,
        raw_is_held: bool,
        now: Duration,
    ) -> (Self, KeyDownDecision) {
        self.prune_recent_releases(now);
        if self.mode == HeldKeyMode::NativeFlag {
            return (
                self,
                KeyDownDecision {
                    is_held: raw_is_held,
                    flush_expired_release: None,
                },
            );
        }
        let norm = normalize_key_name(key);
        if let Some(pending) = self.pending_releases.remove(&norm) {
            return self.resolve_pending_release_on_down(norm, pending, raw_is_held, now);
        }
        if self.pressed.contains_key(&norm) {
            self.pressed.insert(norm, now);
            return (
                self,
                KeyDownDecision {
                    is_held: true,
                    flush_expired_release: None,
                },
            );
        }
        let recent_repeat = self
            .recent_releases
            .remove(&norm)
            .is_some_and(|released_at| within_repeat_window(released_at, now));
        self.pressed.insert(norm, now);
        (
            self,
            KeyDownDecision {
                is_held: raw_is_held || recent_repeat,
                flush_expired_release: None,
            },
        )
    }

    /// Process one key up event and decide whether to defer it against a synthetic X11 release.
    pub fn on_key_up(
        mut self,
        key: &str,
        modifiers_modified: bool,
        defer_activate_release: bool,
        now: Duration,
    ) -> (Self, KeyUpDecision) {
        self.prune_recent_releases(now);
        if self.mode == HeldKeyMode::NativeFlag {
            return (self, KeyUpDecision::Pass);
        }
        let norm = normalize_key_name(key);
        self.pressed.remove(&norm);
        self.recent_releases.insert(norm.clone(), now);
        if defer_activate_release && !modifiers_modified && is_activate_key(&norm) {
            let id = self.allocate_release_id();
            self.pending_releases.insert(
                norm,
                PendingRelease {
                    id,
                    released_at: now,
                },
            );
            return (
                self,
                KeyUpDecision::Defer {
                    id,
                    delay: X11_REPEAT_RELEASE_WINDOW,
                },
            );
        }
        (self, KeyUpDecision::Pass)
    }

    /// Resolve a deferred key up timer when its wait window elapses.
    pub fn on_release_timer(
        mut self,
        key: &str,
        id: u64,
        now: Duration,
    ) -> (Self, ReleaseTimerDecision) {
        self.prune_recent_releases(now);
        let norm = normalize_key_name(key);
        let matches = self
            .pending_releases
            .get(&norm)
            .is_some_and(|pending| pending.id == id);
        if !matches {
            return (self, ReleaseTimerDecision::Ignore);
        }
        self.pending_releases.remove(&norm);
        (self, ReleaseTimerDecision::Dispatch)
    }

    /// Clear pressed and deferred keys when the window loses focus and may miss releases.
    pub fn on_window_deactivated(mut self) -> Self {
        self.pressed.clear();
        self.recent_releases.clear();
        self.pending_releases.clear();
        self
    }

    fn resolve_pending_release_on_down(
        mut self,
        norm: String,
        pending: PendingRelease,
        raw_is_held: bool,
        now: Duration,
    ) -> (Self, KeyDownDecision) {
        self.recent_releases.remove(&norm);
        self.pressed.insert(norm, now);
        if within_repeat_window(pending.released_at, now) {
            return (
                self,
                KeyDownDecision {
                    is_held: true,
                    flush_expired_release: None,
                },
            );
        }
        (
            self,
            KeyDownDecision {
                is_held: raw_is_held,
                flush_expired_release: Some(pending.id),
            },
        )
    }

    fn allocate_release_id(&mut self) -> u64 {
        let next = self.next_release_id.wrapping_add(1);
        self.next_release_id = if next == 0 { 1 } else { next };
        self.next_release_id
    }

    fn prune_recent_releases(&mut self, now: Duration) {
        self.recent_releases
            .retain(|_, released_at| within_repeat_window(*released_at, now));
    }
}

/// Normalize a GPUI key name so space spellings and shifted letters match one physical key.
pub fn normalize_key_name(key: &str) -> String {
    if key == " " {
        return String::from("space");
    }
    key.to_ascii_lowercase()
}

/// Report whether a key name is an Enter or Space button activation key.
pub fn is_activate_key(key: &str) -> bool {
    matches!(key, "enter" | "space" | " ")
}

fn within_repeat_window(released_at: Duration, now: Duration) -> bool {
    now.saturating_sub(released_at) <= X11_REPEAT_RELEASE_WINDOW
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn compositor_name_selects_x11_mode_only_for_x11() {
        assert_eq!(HeldKeyMode::from_compositor("X11"), HeldKeyMode::X11);
        assert_eq!(
            HeldKeyMode::from_compositor("Wayland"),
            HeldKeyMode::NativeFlag
        );
        assert_eq!(HeldKeyMode::from_compositor(""), HeldKeyMode::NativeFlag);
        assert_eq!(
            HeldKeyMode::from_compositor("headless"),
            HeldKeyMode::NativeFlag
        );
    }

    #[test]
    fn native_mode_trusts_platform_flag_and_never_defers_key_up() {
        let state = HeldKeyState::new(HeldKeyMode::NativeFlag);
        let (state, d1) = state.on_key_down("enter", false, ms(0));
        assert!(!d1.is_held);
        let (state, d2) = state.on_key_down("enter", false, ms(5));
        assert!(!d2.is_held);
        let (state, d3) = state.on_key_down("enter", true, ms(10));
        assert!(d3.is_held);
        let (_, up) = state.on_key_up("space", false, true, ms(15));
        assert_eq!(up, KeyUpDecision::Pass);
    }

    #[test]
    fn x11_coalesced_repeat_without_key_up_marks_second_press_as_held() {
        let state = HeldKeyState::new(HeldKeyMode::X11);
        let (state, first) = state.on_key_down("space", false, ms(0));
        assert!(!first.is_held);
        let (state, repeat_one) = state.on_key_down("space", false, ms(500));
        assert!(repeat_one.is_held);
        let (state, repeat_two) = state.on_key_down(" ", false, ms(533));
        assert!(repeat_two.is_held);
        let (state, up) = state.on_key_up("space", false, true, ms(600));
        let KeyUpDecision::Defer { id, delay } = up else {
            panic!("expected deferred release on X11 activate key");
        };
        assert_eq!(delay, X11_REPEAT_RELEASE_WINDOW);
        let (state, timer) = state.on_release_timer("space", id, ms(620));
        assert_eq!(timer, ReleaseTimerDecision::Dispatch);
        let (_, fresh) = state.on_key_down("space", false, ms(650));
        assert!(!fresh.is_held);
    }

    #[test]
    fn x11_split_batch_false_release_is_cancelled_and_next_press_is_held() {
        let state = HeldKeyState::new(HeldKeyMode::X11);
        let (state, first) = state.on_key_down("space", false, ms(0));
        assert!(!first.is_held);

        let (state, fake_up) = state.on_key_up("space", false, true, ms(500));
        let KeyUpDecision::Defer { id: fake_id, .. } = fake_up else {
            panic!("expected deferred release");
        };

        let (state, repeat) = state.on_key_down("space", false, ms(502));
        assert!(repeat.is_held);
        assert_eq!(repeat.flush_expired_release, None);

        let (state, stale_timer) = state.on_release_timer("space", fake_id, ms(520));
        assert_eq!(stale_timer, ReleaseTimerDecision::Ignore);

        let (state, real_up) = state.on_key_up("space", false, true, ms(600));
        let KeyUpDecision::Defer { id: real_id, .. } = real_up else {
            panic!("expected deferred real release");
        };
        let (_, timer) = state.on_release_timer("space", real_id, ms(620));
        assert_eq!(timer, ReleaseTimerDecision::Dispatch);
    }

    #[test]
    fn x11_text_field_release_not_deferred_still_marks_immediate_repeat_as_held() {
        let state = HeldKeyState::new(HeldKeyMode::X11);
        let (state, first) = state.on_key_down("enter", false, ms(0));
        assert!(!first.is_held);
        let (state, fake_up) = state.on_key_up("enter", false, false, ms(500));
        assert_eq!(fake_up, KeyUpDecision::Pass);
        let (state, repeat) = state.on_key_down("enter", false, ms(520));
        assert!(repeat.is_held);
        let (state, real_up) = state.on_key_up("enter", false, false, ms(600));
        assert_eq!(real_up, KeyUpDecision::Pass);
        let (_, second_real) = state.on_key_down("enter", false, ms(621));
        assert!(!second_real.is_held);
    }

    #[test]
    fn x11_two_quick_real_presses_beyond_repeat_window_stay_two_real_presses() {
        let state = HeldKeyState::new(HeldKeyMode::X11);
        let (state, first) = state.on_key_down("enter", false, ms(0));
        assert!(!first.is_held);
        let (state, up1) = state.on_key_up("enter", false, true, ms(30));
        let KeyUpDecision::Defer { id: id1, .. } = up1 else {
            panic!("expected deferred release");
        };
        let (state, second) = state.on_key_down("enter", false, ms(55));
        assert!(!second.is_held);
        assert_eq!(second.flush_expired_release, Some(id1));
        let (state, stale) = state.on_release_timer("enter", id1, ms(60));
        assert_eq!(stale, ReleaseTimerDecision::Ignore);
        let (state, up2) = state.on_key_up("enter", false, true, ms(90));
        let KeyUpDecision::Defer { id: id2, .. } = up2 else {
            panic!("expected deferred second release");
        };
        let (_, timer2) = state.on_release_timer("enter", id2, ms(110));
        assert_eq!(timer2, ReleaseTimerDecision::Dispatch);
    }

    #[test]
    fn x11_holding_space_across_tab_keeps_space_held_without_affecting_tab() {
        let state = HeldKeyState::new(HeldKeyMode::X11);
        let (state, space_down) = state.on_key_down("space", false, ms(0));
        assert!(!space_down.is_held);
        let (state, tab_down) = state.on_key_down("tab", false, ms(80));
        assert!(!tab_down.is_held);
        let (state, tab_up) = state.on_key_up("tab", false, true, ms(110));
        assert_eq!(tab_up, KeyUpDecision::Pass);
        let (_, space_repeat) = state.on_key_down("space", false, ms(500));
        assert!(space_repeat.is_held);
    }

    #[test]
    fn window_deactivation_clears_pressed_and_pending_releases() {
        let state = HeldKeyState::new(HeldKeyMode::X11);
        let (state, _) = state.on_key_down("enter", false, ms(0));
        let (state, up) = state.on_key_up("space", false, true, ms(10));
        let KeyUpDecision::Defer { id, .. } = up else {
            panic!("expected deferred release");
        };
        let state = state.on_window_deactivated();
        let (state, timer) = state.on_release_timer("space", id, ms(30));
        assert_eq!(timer, ReleaseTimerDecision::Ignore);
        let (_, fresh_enter) = state.on_key_down("enter", false, ms(50));
        assert!(!fresh_enter.is_held);
    }
}
