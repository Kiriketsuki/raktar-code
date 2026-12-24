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
    /// The first draw of a thread and a draft return no change.
    pub(crate) fn observe(&mut self, thread_id: Option<&str>, height: f32) -> Option<f32> {
        let same_thread = thread_id.is_some() && self.thread_id.as_deref() == thread_id;
        let delta = height - self.height;
        let changed = delta.abs() >= HEIGHT_STEP;
        self.thread_id = thread_id.map(str::to_string);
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
        assert_eq!(column.observe(Some("t1"), 40.0), None);
        assert_eq!(column.observe(Some("t1"), 70.0), Some(30.0));
        assert_eq!(column.observe(Some("t1"), 70.2), None);
        assert_eq!(column.observe(Some("t1"), 30.0), Some(-40.0));
        assert_eq!(column.observe(Some("t2"), 0.0), None);
        column.forget_thread();
        assert_eq!(column.observe(Some("t2"), 30.0), None);
        assert_eq!(column.observe(None, 60.0), None);
        assert_eq!(column.observe(None, 0.0), None);
        assert!(column.height().abs() < HEIGHT_STEP);
    }
}
