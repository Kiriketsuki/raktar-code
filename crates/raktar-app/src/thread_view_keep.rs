//! Closed thread view cache of spec 14 B18.

use std::collections::VecDeque;
use std::time::Instant;

use raktar_client::{ThreadEvent, ThreadPhase, ThreadView};

pub const MAX_CLOSED_THREAD_VIEWS: usize = 10;

#[derive(Debug, Clone, Default)]
pub struct ClosedThreadViews {
    entries: VecDeque<(String, ThreadView)>,
}

impl ClosedThreadViews {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take(&mut self, thread_id: &str) -> Option<ThreadView> {
        let index = self
            .entries
            .iter()
            .position(|(id, _view)| id == thread_id)?;
        self.entries.remove(index).map(|(_id, view)| view)
    }

    pub fn close(&mut self, thread_id: String, view: ThreadView, now: Instant) {
        let (view, _action) = view.apply(ThreadEvent::ViewClosed, now);
        if view.phase() == ThreadPhase::Empty || view.phase() == ThreadPhase::Deleted {
            return;
        }
        if let Some(index) = self.entries.iter().position(|(id, _)| *id == thread_id) {
            self.entries.remove(index);
        }
        while self.entries.len() >= MAX_CLOSED_THREAD_VIEWS {
            self.entries.pop_front();
        }
        self.entries.push_back((thread_id, view));
    }

    pub fn tick(&mut self, now: Instant) {
        for (_thread_id, view) in self.entries.iter_mut() {
            let taken = std::mem::take(view);
            let (next, _action) = taken.apply(ThreadEvent::Tick, now);
            *view = next;
        }
        self.entries
            .retain(|(_thread_id, view)| view.phase() != ThreadPhase::Empty);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_client::ThreadEvent;
    use raktar_wire::ThreadSnapshot;
    use serde_json::json;

    fn live_view(cursor: u64, now: Instant) -> ThreadView {
        let view = ThreadView::new();
        let (view, _) = view.apply(ThreadEvent::ViewOpened, now);
        let snapshot = ThreadSnapshot {
            cursor,
            projection: json!({"thread": {"thread_id": "t", "title": "Alpha"}}),
            older_page_token: None,
            has_older_items: None,
        };
        let (view, _) = view.apply(ThreadEvent::Snapshot(snapshot), now);
        let (view, _) = view.apply(ThreadEvent::Marker, now);
        view
    }

    #[test]
    fn app_keeps_at_most_ten_closed_views_and_drops_the_oldest() {
        let now = Instant::now();
        let mut cache = ClosedThreadViews::new();
        for index in 0..11_u64 {
            cache.close(format!("t{index}"), live_view(index, now), now);
        }
        assert!(cache.take("t0").is_none());
        assert!(cache.take("t1").is_some());
        assert!(cache.take("t10").is_some());
    }
}
