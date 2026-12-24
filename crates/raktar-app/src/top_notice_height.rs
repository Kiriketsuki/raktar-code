//! Pure rule for the reader place when the height of the notice column changes.
//! Spec 10 B81 and 13 B47.

const HEIGHT_STEP: f32 = 0.5;

#[derive(Debug, Clone, Default)]
pub(crate) struct TopNoticeHeight {
    thread_id: Option<String>,
    height: f32,
}

impl TopNoticeHeight {
    pub(crate) fn height(&self) -> f32 {
        self.height
    }

    /// The next draw is the first draw of a thread.
    pub(crate) fn forget_thread(&mut self) {
        self.thread_id = None;
    }

    /// Records one drawn height. Returns the change that moves the reader.
    /// Draws without the timeline and the first draw with the timeline return no change.
    pub(crate) fn observe(
        &mut self,
        thread_id: Option<&str>,
        timeline_shown: bool,
        height: f32,
    ) -> Option<f32> {
        let active_thread = timeline_shown.then_some(thread_id).flatten();
        let same_thread = active_thread.is_some() && self.thread_id.as_deref() == active_thread;
        let delta = height - self.height;
        let changed = delta.abs() >= HEIGHT_STEP;
        self.thread_id = active_thread.map(str::to_string);
        if changed {
            self.height = height;
        }
        (same_thread && changed).then_some(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn b47_height_moves_the_reader_only_in_the_same_thread() {
        let mut column = TopNoticeHeight::default();
        assert_eq!(column.observe(Some("t1"), true, 40.0), None);
        assert_eq!(column.observe(Some("t1"), true, 70.0), Some(30.0));
        assert_eq!(column.observe(Some("t1"), true, 70.2), None);
        assert_eq!(column.observe(Some("t1"), true, 30.0), Some(-40.0));
        assert_eq!(column.observe(Some("t2"), true, 0.0), None);
        column.forget_thread();
        assert_eq!(column.observe(Some("t2"), true, 30.0), None);
        assert_eq!(column.observe(None, false, 60.0), None);
        assert_eq!(column.observe(None, false, 0.0), None);
        assert!(column.height().abs() < HEIGHT_STEP);
    }

    #[test]
    fn v1_loading_and_failed_draws_do_not_consume_the_first_timeline_draw() {
        let mut column = TopNoticeHeight::default();
        assert_eq!(column.observe(Some("t1"), false, 40.0), None);
        assert_eq!(column.observe(Some("t1"), false, 50.0), None);
        assert_eq!(column.observe(Some("t1"), true, 90.0), None);
        assert_eq!(column.observe(Some("t1"), true, 50.0), Some(-40.0));
        assert_eq!(column.observe(Some("t1"), false, 50.0), None);
        assert_eq!(column.observe(Some("t1"), true, 95.0), None);
        assert_eq!(column.observe(Some("t1"), true, 120.0), Some(25.0));
    }
}
