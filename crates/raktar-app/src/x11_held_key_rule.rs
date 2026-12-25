//! Pure X11 held-key decision rule for Enter and Space auto-repeat.

/// X11 keysym for the main Return key.
pub const KEYSYM_RETURN: u32 = 0xff0d;

/// X11 keysym for the keypad Enter key.
pub const KEYSYM_KP_ENTER: u32 = 0xff8d;

/// X11 keysym for the Space key.
pub const KEYSYM_SPACE: u32 = 0x0020;

/// Byte length of the X11 keymap bit vector.
pub const KEYMAP_BYTE_LEN: usize = 32;

const BITS_PER_BYTE: u8 = 8;
const KEY_NAME_ENTER: &str = "enter";
const KEY_NAME_SPACE: &str = "space";
const KEY_NAME_SPACE_CHAR: &str = " ";

/// Key tracked by the X11 auto-repeat rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackedKey {
    Enter,
    Space,
}

impl TrackedKey {
    /// Maps a key event name to a tracked key when applicable.
    pub fn from_key_name(key: &str) -> Option<Self> {
        match key {
            KEY_NAME_ENTER => Some(Self::Enter),
            KEY_NAME_SPACE | KEY_NAME_SPACE_CHAR => Some(Self::Space),
            _ => None,
        }
    }
}

/// Kind of key transition passed to the rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEventKind {
    Press,
    Release,
}

/// Result of asking the X11 server whether a tracked key is still down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerKeyState {
    Down,
    Up,
    NoAnswer,
}

/// Inputs for one step of the held-key decision rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRuleInput {
    pub key: Option<TrackedKey>,
    pub kind: KeyEventKind,
    pub platform_is_held: bool,
    pub x11_active: bool,
    pub server_state: Option<ServerKeyState>,
}

/// Output decision produced for one key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRuleDecision {
    pub effective_is_held: bool,
    pub suppress_release: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum KeySlotState {
    #[default]
    Up,
    Down,
    RepeatPending,
}

/// Per-key state tracked across press and release events on X11.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeldKeyRuleState {
    enter: KeySlotState,
    space: KeySlotState,
}

impl HeldKeyRuleState {
    /// Creates initial state with both tracked keys released.
    pub fn new() -> Self {
        Self::default()
    }

    /// Evaluates one key event and returns the next state and decision.
    pub fn step(self, input: KeyRuleInput) -> (Self, KeyRuleDecision) {
        let Some(tracked) = input.key else {
            return (self, passthrough_decision(input));
        };
        if !input.x11_active {
            return (self, passthrough_decision(input));
        }
        let current = self.slot(tracked);
        let (next_slot, decision) = step_tracked_slot(current, input);
        (self.with_slot(tracked, next_slot), decision)
    }

    /// Resets both tracked keys to released when the window loses focus.
    pub fn on_window_deactivated(self) -> Self {
        Self {
            enter: KeySlotState::Up,
            space: KeySlotState::Up,
        }
    }

    fn slot(self, key: TrackedKey) -> KeySlotState {
        match key {
            TrackedKey::Enter => self.enter,
            TrackedKey::Space => self.space,
        }
    }

    fn with_slot(self, key: TrackedKey, state: KeySlotState) -> Self {
        match key {
            TrackedKey::Enter => Self {
                enter: state,
                space: self.space,
            },
            TrackedKey::Space => Self {
                enter: self.enter,
                space: state,
            },
        }
    }
}

fn passthrough_decision(input: KeyRuleInput) -> KeyRuleDecision {
    let effective_is_held = match input.kind {
        KeyEventKind::Press => input.platform_is_held,
        KeyEventKind::Release => false,
    };
    KeyRuleDecision {
        effective_is_held,
        suppress_release: false,
    }
}

fn step_tracked_slot(
    current: KeySlotState,
    input: KeyRuleInput,
) -> (KeySlotState, KeyRuleDecision) {
    match input.kind {
        KeyEventKind::Press => {
            let effective_is_held = input.platform_is_held || current != KeySlotState::Up;
            (
                KeySlotState::Down,
                KeyRuleDecision {
                    effective_is_held,
                    suppress_release: false,
                },
            )
        }
        KeyEventKind::Release => {
            let server_state = input.server_state.unwrap_or(ServerKeyState::NoAnswer);
            let (next_slot, suppress_release) = match server_state {
                ServerKeyState::Down => (KeySlotState::RepeatPending, true),
                ServerKeyState::Up | ServerKeyState::NoAnswer => (KeySlotState::Up, false),
            };
            (
                next_slot,
                KeyRuleDecision {
                    effective_is_held: false,
                    suppress_release,
                },
            )
        }
    }
}

/// Returns true only when the caller should query the X11 server keymap.
pub fn should_query_server(x11_active: bool, key: Option<TrackedKey>, kind: KeyEventKind) -> bool {
    x11_active && key.is_some() && kind == KeyEventKind::Release
}

/// Hardware keycodes mapped to tracked keys in the active X11 layout.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrackedKeycodes {
    pub enter: Vec<u8>,
    pub space: Vec<u8>,
}

impl TrackedKeycodes {
    /// Returns the keycodes mapped to the given tracked key.
    pub fn for_key(&self, key: TrackedKey) -> &[u8] {
        match key {
            TrackedKey::Enter => &self.enter,
            TrackedKey::Space => &self.space,
        }
    }

    /// Returns true when no keycodes are mapped to the given tracked key.
    pub fn is_empty_for(&self, key: TrackedKey) -> bool {
        self.for_key(key).is_empty()
    }
}

/// Extracts Enter and Space keycodes from an X11 keyboard mapping reply.
pub fn extract_tracked_keycodes(
    min_keycode: u8,
    keysyms_per_keycode: u8,
    keysyms: &[u32],
) -> TrackedKeycodes {
    let mut tracked = TrackedKeycodes::default();
    if keysyms_per_keycode == 0 {
        return tracked;
    }
    let width = usize::from(keysyms_per_keycode);
    for (offset, row) in keysyms.chunks_exact(width).enumerate() {
        let Ok(offset_u8) = u8::try_from(offset) else {
            break;
        };
        let Some(keycode) = min_keycode.checked_add(offset_u8) else {
            break;
        };
        if row.contains(&KEYSYM_RETURN) || row.contains(&KEYSYM_KP_ENTER) {
            tracked.enter.push(keycode);
        }
        if row.contains(&KEYSYM_SPACE) {
            tracked.space.push(keycode);
        }
    }
    tracked
}

/// Checks whether any listed keycode bit is set in a 32-byte X11 keymap.
pub fn any_keycode_down(keymap: &[u8], keycodes: &[u8]) -> Option<bool> {
    if keymap.len() < KEYMAP_BYTE_LEN || keycodes.is_empty() {
        return None;
    }
    Some(keycodes.iter().any(|&code| {
        let byte_index = usize::from(code / BITS_PER_BYTE);
        let bit_mask = 1u8 << (code % BITS_PER_BYTE);
        keymap
            .get(byte_index)
            .is_some_and(|byte| (byte & bit_mask) != 0)
    }))
}

/// Converts a keymap check into the server key state for the rule.
pub fn server_state_from_keymap(keymap: &[u8], keycodes: &[u8]) -> ServerKeyState {
    match any_keycode_down(keymap, keycodes) {
        Some(true) => ServerKeyState::Down,
        Some(false) => ServerKeyState::Up,
        None => ServerKeyState::NoAnswer,
    }
}

/// Allows logging at most one warning after a missing server answer.
pub fn should_log_query_warning(already_logged: bool, answer: ServerKeyState) -> bool {
    !already_logged && answer == ServerKeyState::NoAnswer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Option<TrackedKey>, x11_active: bool, platform_is_held: bool) -> KeyRuleInput {
        KeyRuleInput {
            key,
            kind: KeyEventKind::Press,
            platform_is_held,
            x11_active,
            server_state: None,
        }
    }

    fn release(
        key: Option<TrackedKey>,
        x11_active: bool,
        server_state: Option<ServerKeyState>,
    ) -> KeyRuleInput {
        KeyRuleInput {
            key,
            kind: KeyEventKind::Release,
            platform_is_held: false,
            x11_active,
            server_state,
        }
    }

    fn set_keymap_bit(keymap: &mut [u8; KEYMAP_BYTE_LEN], code: u8) {
        let byte_index = usize::from(code / BITS_PER_BYTE);
        let bit_mask = 1u8 << (code % BITS_PER_BYTE);
        if let Some(byte) = keymap.get_mut(byte_index) {
            *byte |= bit_mask;
        }
    }

    #[test]
    fn from_key_name_matches_enter_and_space_only() {
        assert_eq!(TrackedKey::from_key_name("enter"), Some(TrackedKey::Enter));
        assert_eq!(TrackedKey::from_key_name("space"), Some(TrackedKey::Space));
        assert_eq!(TrackedKey::from_key_name(" "), Some(TrackedKey::Space));
        assert_eq!(TrackedKey::from_key_name("tab"), None);
        assert_eq!(TrackedKey::from_key_name("escape"), None);
        assert_eq!(TrackedKey::from_key_name("a"), None);
    }

    #[test]
    fn should_query_server_only_for_x11_tracked_release() {
        let enter = Some(TrackedKey::Enter);
        let space = Some(TrackedKey::Space);
        assert!(should_query_server(true, enter, KeyEventKind::Release));
        assert!(should_query_server(true, space, KeyEventKind::Release));
        assert!(!should_query_server(true, enter, KeyEventKind::Press));
        assert!(!should_query_server(true, space, KeyEventKind::Press));
        assert!(!should_query_server(false, enter, KeyEventKind::Release));
        assert!(!should_query_server(false, space, KeyEventKind::Release));
        for other in ["tab", "escape", "a"] {
            let key = TrackedKey::from_key_name(other);
            assert!(!should_query_server(true, key, KeyEventKind::Release));
            assert!(!should_query_server(true, key, KeyEventKind::Press));
        }
    }

    #[test]
    fn normal_short_tap_is_not_held_or_suppressed() {
        let state = HeldKeyRuleState::new();
        let (state, first) = state.step(press(Some(TrackedKey::Enter), true, false));
        assert!(!first.effective_is_held);
        assert!(!first.suppress_release);

        let (state, up) = state.step(release(
            Some(TrackedKey::Enter),
            true,
            Some(ServerKeyState::Up),
        ));
        assert!(!up.effective_is_held);
        assert!(!up.suppress_release);

        let (_state, second) = state.step(press(Some(TrackedKey::Enter), true, false));
        assert!(!second.effective_is_held);
        assert!(!second.suppress_release);
    }

    #[test]
    fn x11_split_repeat_suppresses_fake_releases_and_marks_repeats_held() {
        let space = Some(TrackedKey::Space);
        let down = Some(ServerKeyState::Down);
        let up = Some(ServerKeyState::Up);
        let state = HeldKeyRuleState::new();
        let (state, p1) = state.step(press(space, true, false));
        assert!(!p1.effective_is_held);
        assert!(!p1.suppress_release);

        let (state, r1) = state.step(release(space, true, down));
        assert!(!r1.effective_is_held);
        assert!(r1.suppress_release);

        let (state, p2) = state.step(press(space, true, false));
        assert!(p2.effective_is_held);
        assert!(!p2.suppress_release);

        let (state, r2) = state.step(release(space, true, down));
        assert!(!r2.effective_is_held);
        assert!(r2.suppress_release);

        let (state, p3) = state.step(press(space, true, false));
        assert!(p3.effective_is_held);
        assert!(!p3.suppress_release);

        let (state, r3) = state.step(release(space, true, up));
        assert!(!r3.effective_is_held);
        assert!(!r3.suppress_release);

        let (_state, next) = state.step(press(space, true, false));
        assert!(!next.effective_is_held);
        assert!(!next.suppress_release);
    }

    #[test]
    fn x11_coalesced_repeat_marks_second_press_held() {
        let enter = Some(TrackedKey::Enter);
        let state = HeldKeyRuleState::new();
        let (state, p1) = state.step(press(enter, true, false));
        assert!(!p1.effective_is_held);

        let (state, p2) = state.step(press(enter, true, false));
        assert!(p2.effective_is_held);
        assert!(!p2.suppress_release);

        let (state, r1) = state.step(release(enter, true, Some(ServerKeyState::Up)));
        assert!(!r1.effective_is_held);
        assert!(!r1.suppress_release);

        let (_state, next) = state.step(press(enter, true, false));
        assert!(!next.effective_is_held);
    }

    #[test]
    fn x11_platform_held_press_marks_slot_down() {
        let enter = Some(TrackedKey::Enter);
        let state = HeldKeyRuleState::new();
        let (state, p1) = state.step(press(enter, true, true));
        assert!(p1.effective_is_held);
        assert!(!p1.suppress_release);

        let (_state, p2) = state.step(press(enter, true, false));
        assert!(p2.effective_is_held);
        assert!(!p2.suppress_release);
    }

    #[test]
    fn release_down_without_prior_press_suppresses_and_marks_next_press_held() {
        let enter = Some(TrackedKey::Enter);
        let state = HeldKeyRuleState::new();
        let (state, r1) = state.step(release(enter, true, Some(ServerKeyState::Down)));
        assert!(!r1.effective_is_held);
        assert!(r1.suppress_release);

        let (state, p1) = state.step(press(enter, true, false));
        assert!(p1.effective_is_held);
        assert!(!p1.suppress_release);

        let (_state, r2) = state.step(release(enter, true, Some(ServerKeyState::Up)));
        assert!(!r2.effective_is_held);
        assert!(!r2.suppress_release);
    }

    #[test]
    fn enter_space_and_other_keys_are_independent() {
        let enter = Some(TrackedKey::Enter);
        let space = Some(TrackedKey::Space);
        let state = HeldKeyRuleState::new();
        let (state, space_p1) = state.step(press(space, true, false));
        assert!(!space_p1.effective_is_held);

        let (state, other_p) = state.step(press(None, true, false));
        assert!(!other_p.effective_is_held);
        assert!(!other_p.suppress_release);

        let (state, other_r) = state.step(release(None, true, Some(ServerKeyState::Down)));
        assert!(!other_r.effective_is_held);
        assert!(!other_r.suppress_release);

        let (state, enter_p1) = state.step(press(enter, true, false));
        assert!(!enter_p1.effective_is_held);

        let (state, enter_r1) = state.step(release(enter, true, Some(ServerKeyState::Up)));
        assert!(!enter_r1.suppress_release);

        let (state, space_p2) = state.step(press(space, true, false));
        assert!(space_p2.effective_is_held);

        let (_state, enter_p2) = state.step(press(enter, true, false));
        assert!(!enter_p2.effective_is_held);
    }

    #[test]
    fn server_no_answer_resets_to_up_without_suppressing() {
        let enter = Some(TrackedKey::Enter);
        let state = HeldKeyRuleState::new();
        let (state, p1) = state.step(press(enter, true, false));
        assert!(!p1.effective_is_held);

        let (state, r1) = state.step(release(enter, true, Some(ServerKeyState::NoAnswer)));
        assert!(!r1.effective_is_held);
        assert!(!r1.suppress_release);

        let (state, p2) = state.step(press(enter, true, false));
        assert!(!p2.effective_is_held);

        let (state, r2) = state.step(release(enter, true, None));
        assert!(!r2.suppress_release);

        let (_state, p3) = state.step(press(enter, true, false));
        assert!(!p3.effective_is_held);
    }

    #[test]
    fn non_x11_uses_platform_held_and_never_suppresses() {
        let enter = Some(TrackedKey::Enter);
        let state = HeldKeyRuleState::new();
        let (state, p1) = state.step(press(enter, false, false));
        assert!(!p1.effective_is_held);
        assert!(!p1.suppress_release);

        let (state, p2) = state.step(press(enter, false, true));
        assert!(p2.effective_is_held);
        assert!(!p2.suppress_release);

        let (state, r1) = state.step(release(enter, false, Some(ServerKeyState::Down)));
        assert!(!r1.effective_is_held);
        assert!(!r1.suppress_release);

        let (_state, p3) = state.step(press(enter, false, false));
        assert!(!p3.effective_is_held);
    }

    #[test]
    fn window_deactivation_resets_both_keys_to_up() {
        let state = HeldKeyRuleState::new();
        let (state, _) = state.step(press(Some(TrackedKey::Enter), true, false));
        let (state, _) = state.step(press(Some(TrackedKey::Space), true, false));
        let state = state.on_window_deactivated();

        let (state, enter_next) = state.step(press(Some(TrackedKey::Enter), true, false));
        assert!(!enter_next.effective_is_held);
        let (_state, space_next) = state.step(press(Some(TrackedKey::Space), true, false));
        assert!(!space_next.effective_is_held);
    }

    #[test]
    fn extract_tracked_keycodes_finds_multiple_keys_and_columns() {
        let keysyms = [
            KEYSYM_RETURN,
            0x0000,
            0x0000,
            0x0000,
            0x0000,
            KEYSYM_SPACE,
            0x0000,
            0x0000,
            0x0000,
            0x0000,
            KEYSYM_KP_ENTER,
            0x0000,
            KEYSYM_RETURN,
            KEYSYM_KP_ENTER,
            0x0000,
            0x0000,
        ];
        let tracked = extract_tracked_keycodes(36, 4, &keysyms);
        assert_eq!(tracked.enter, vec![36, 38, 39]);
        assert_eq!(tracked.space, vec![37]);
        assert_eq!(tracked.for_key(TrackedKey::Enter), &[36, 38, 39]);
        assert_eq!(tracked.for_key(TrackedKey::Space), &[37]);
        assert!(!tracked.is_empty_for(TrackedKey::Enter));
        assert!(!tracked.is_empty_for(TrackedKey::Space));
    }

    #[test]
    fn extract_tracked_keycodes_handles_zero_width_short_slices_and_max_keycode() {
        let empty = extract_tracked_keycodes(8, 0, &[KEYSYM_RETURN, KEYSYM_SPACE]);
        assert!(empty.is_empty_for(TrackedKey::Enter));
        assert!(empty.is_empty_for(TrackedKey::Space));

        let short = extract_tracked_keycodes(10, 3, &[KEYSYM_SPACE, 0, 0, KEYSYM_RETURN]);
        assert!(short.is_empty_for(TrackedKey::Enter));
        assert_eq!(short.space, vec![10]);

        let boundary =
            extract_tracked_keycodes(254, 1, &[KEYSYM_SPACE, KEYSYM_RETURN, KEYSYM_KP_ENTER]);
        assert_eq!(boundary.space, vec![254]);
        assert_eq!(boundary.enter, vec![255]);
    }

    #[test]
    fn server_state_from_keymap_checks_bit_positions_and_multiple_codes() {
        let mut keymap = [0u8; KEYMAP_BYTE_LEN];
        assert_eq!(
            server_state_from_keymap(&keymap, &[36, 104]),
            ServerKeyState::Up
        );

        set_keymap_bit(&mut keymap, 104);
        assert_eq!(any_keycode_down(&keymap, &[36, 104]), Some(true));
        assert_eq!(
            server_state_from_keymap(&keymap, &[36, 104]),
            ServerKeyState::Down
        );
        assert_eq!(server_state_from_keymap(&keymap, &[36]), ServerKeyState::Up);

        let mut edge_keymap = [0u8; KEYMAP_BYTE_LEN];
        set_keymap_bit(&mut edge_keymap, 0);
        set_keymap_bit(&mut edge_keymap, 7);
        set_keymap_bit(&mut edge_keymap, 255);
        assert_eq!(edge_keymap.first().copied(), Some(0b1000_0001));
        assert_eq!(edge_keymap.get(31).copied(), Some(0b1000_0000));
        assert_eq!(any_keycode_down(&edge_keymap, &[0]), Some(true));
        assert_eq!(any_keycode_down(&edge_keymap, &[7]), Some(true));
        assert_eq!(any_keycode_down(&edge_keymap, &[255]), Some(true));
        assert_eq!(any_keycode_down(&edge_keymap, &[1, 6, 254]), Some(false));

        let short_keymap = [0u8; KEYMAP_BYTE_LEN - 1];
        assert_eq!(any_keycode_down(&short_keymap, &[36]), None);
        assert_eq!(
            server_state_from_keymap(&short_keymap, &[36]),
            ServerKeyState::NoAnswer
        );
        assert_eq!(any_keycode_down(&keymap, &[]), None);
        assert_eq!(
            server_state_from_keymap(&keymap, &[]),
            ServerKeyState::NoAnswer
        );
    }

    #[test]
    fn should_log_query_warning_fires_once_on_no_answer() {
        assert!(should_log_query_warning(false, ServerKeyState::NoAnswer));
        assert!(!should_log_query_warning(true, ServerKeyState::NoAnswer));
        assert!(!should_log_query_warning(false, ServerKeyState::Down));
        assert!(!should_log_query_warning(false, ServerKeyState::Up));
        assert!(!should_log_query_warning(true, ServerKeyState::Down));
        assert!(!should_log_query_warning(true, ServerKeyState::Up));
    }
}
