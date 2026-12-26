//! Bounded deadline calculation for Wayland poll and flush retries.

use std::time::{Duration, Instant};

/// Return the remaining positive duration before `deadline`, or `None` once expired.
pub(crate) fn remaining_timeout(now: Instant, deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(now)
        .filter(|remaining| !remaining.is_zero())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::remaining_timeout;

    #[test]
    fn remaining_timeout_returns_positive_rest_before_deadline() {
        let now = Instant::now();
        let rest = Duration::from_millis(75);
        assert_eq!(remaining_timeout(now, now + rest), Some(rest));
    }

    #[test]
    fn remaining_timeout_returns_none_at_or_after_deadline() {
        let now = Instant::now();
        assert_eq!(remaining_timeout(now, now), None);
        let past = now.checked_sub(Duration::from_millis(1)).unwrap_or(now);
        assert_eq!(remaining_timeout(now, past), None);
    }
}
