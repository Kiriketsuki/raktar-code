//! Pure follow state and kept places of spec 11 B25 to B29.

use std::collections::{BTreeSet, HashMap, VecDeque};

/// Distance from the live end that still counts as the end band, in logical pixels.
pub const END_BAND: f32 = crate::theme::TIMELINE_END_BAND;
/// Number of threads whose place stays in memory. Spec 11 B25.
pub const KEPT_PLACE_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowMode {
    Following,
    Released { at_end: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FollowState {
    mode: FollowMode,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FollowEvent {
    ThreadOpened,
    NewContent,
    PersonScrolled { distance_from_end: f32 },
    JumpToEnd,
    Left,
    Returned { follow_was_on: bool, at_end: bool },
}

impl Default for FollowState {
    fn default() -> Self {
        Self::new()
    }
}

impl FollowState {
    pub const fn new() -> Self {
        Self {
            mode: FollowMode::Following,
        }
    }

    pub const fn mode(self) -> FollowMode {
        self.mode
    }

    pub const fn is_following(self) -> bool {
        matches!(self.mode, FollowMode::Following)
    }

    pub const fn shows_scroll_to_end(self) -> bool {
        matches!(self.mode, FollowMode::Released { at_end: false })
    }

    pub fn apply(self, event: FollowEvent) -> Self {
        match event {
            FollowEvent::ThreadOpened | FollowEvent::JumpToEnd => Self::following(),
            FollowEvent::Returned {
                follow_was_on,
                at_end,
            } => Self::restored(follow_was_on, at_end),
            FollowEvent::NewContent => self.on_new_content(),
            FollowEvent::PersonScrolled { distance_from_end } => {
                self.on_person_scrolled(distance_from_end)
            }
            FollowEvent::Left => self.on_left(),
        }
    }

    const fn following() -> Self {
        Self {
            mode: FollowMode::Following,
        }
    }

    const fn restored(follow_was_on: bool, at_end: bool) -> Self {
        Self {
            mode: if follow_was_on {
                FollowMode::Following
            } else {
                FollowMode::Released { at_end }
            },
        }
    }

    const fn on_new_content(self) -> Self {
        match self.mode {
            FollowMode::Following => self,
            FollowMode::Released { .. } => Self {
                mode: FollowMode::Released { at_end: false },
            },
        }
    }

    fn on_person_scrolled(self, distance_from_end: f32) -> Self {
        let at_end = distance_from_end <= END_BAND;
        Self {
            mode: match (self.mode, at_end) {
                (FollowMode::Following, true) => FollowMode::Following,
                (FollowMode::Following, false) => FollowMode::Released { at_end: false },
                (FollowMode::Released { at_end: true }, true) => {
                    FollowMode::Released { at_end: true }
                }
                (FollowMode::Released { .. }, false) => FollowMode::Released { at_end: false },
                (FollowMode::Released { at_end: false }, true) => FollowMode::Following,
            },
        }
    }

    const fn on_left(self) -> Self {
        match self.mode {
            FollowMode::Following => Self {
                mode: FollowMode::Released { at_end: true },
            },
            FollowMode::Released { at_end } => Self {
                mode: FollowMode::Released { at_end },
            },
        }
    }
}

/// Place of one thread that the person left. Spec 11 B25.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPlace {
    pub first_row: String,
    pub block_index: Option<usize>,
    pub offset: i32,
    pub open_rows: BTreeSet<String>,
    pub open_folds: BTreeSet<String>,
    pub expanded_rows: BTreeSet<String>,
    pub follow_was_on: bool,
    pub at_end: bool,
}

impl KeptPlace {
    pub fn return_event(&self) -> FollowEvent {
        FollowEvent::Returned {
            follow_was_on: self.follow_was_on,
            at_end: self.at_end,
        }
    }
}

/// Last left place of each thread. It lives in memory only. Spec 11 B25.
#[derive(Debug, Clone, Default)]
pub struct KeptPlaces {
    order: VecDeque<String>,
    places: HashMap<String, KeptPlace>,
}

impl KeptPlaces {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put(&mut self, thread_id: &str, place: KeptPlace) {
        self.places.insert(thread_id.to_string(), place);
        self.order.retain(|id| id != thread_id);
        self.order.push_back(thread_id.to_string());
        while self.order.len() > KEPT_PLACE_LIMIT {
            if let Some(oldest) = self.order.pop_front() {
                self.places.remove(&oldest);
            }
        }
    }

    pub fn take(&mut self, thread_id: &str) -> Option<KeptPlace> {
        self.order.retain(|id| id != thread_id);
        self.places.remove(thread_id)
    }

    pub fn get(&self, thread_id: &str) -> Option<&KeptPlace> {
        self.places.get(thread_id)
    }

    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }
}
