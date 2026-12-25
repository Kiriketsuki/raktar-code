use std::time::Duration;

use raktar_core::{TextStream, text_stream_end, text_stream_push, text_stream_quiet};
use raktar_provider_acp::{ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus};

use super::super::data::TurnContext;
use super::WorkerActor;
use super::state::monotonic_ms;

/// Holds streamed text for one turn and releases it under spec 05 B133 to B139.
#[derive(Default)]
pub(super) struct StreamingText {
    active: Option<ActiveText>,
}

struct ActiveText {
    item_id: String,
    kind: ActivityKind,
    stream: TextStream,
}

impl StreamingText {
    pub(super) fn on_change(
        &mut self,
        change: ActivityItemChange,
        now_ms: u64,
    ) -> Vec<ActivityItemChange> {
        let ActivityItemChange {
            item_id,
            kind,
            status,
            streaming,
            body,
        } = change;
        let text = match body {
            ActivityBody::TextPart { text }
                if matches!(kind, ActivityKind::Message | ActivityKind::Reasoning) =>
            {
                text
            }
            other => return passthrough_change(item_id, kind, status, streaming, other),
        };
        let matches_active = matches!(&self.active, Some(active) if active.item_id == item_id);
        if status != ActivityStatus::Running && text.is_empty() && !matches_active {
            return Vec::new();
        }
        let mut out = Vec::new();
        let different_item = self.active.is_some() && !matches_active;
        if different_item && let Some(finished) = self.finish(ActivityStatus::Completed, now_ms) {
            out.push(finished);
        }
        if status == ActivityStatus::Running {
            self.on_running(&item_id, kind, &text, now_ms, &mut out);
        } else {
            self.on_complete(item_id, kind, status, text, now_ms, &mut out);
        }
        out
    }

    fn on_running(
        &mut self,
        item_id: &str,
        kind: ActivityKind,
        text: &str,
        now_ms: u64,
        out: &mut Vec<ActivityItemChange>,
    ) {
        if self.active.is_none() {
            self.active = Some(ActiveText {
                item_id: item_id.to_string(),
                kind,
                stream: TextStream::default(),
            });
        }
        let Some(active) = self.active.as_mut() else {
            return;
        };
        let step = text_stream_push(std::mem::take(&mut active.stream), text, now_ms);
        active.stream = step.stream;
        if let Some(released) = step.release {
            out.push(released_change(
                &active.item_id,
                active.kind,
                ActivityStatus::Running,
                true,
                released,
            ));
        }
    }

    fn on_complete(
        &mut self,
        item_id: String,
        kind: ActivityKind,
        status: ActivityStatus,
        text: String,
        now_ms: u64,
        out: &mut Vec<ActivityItemChange>,
    ) {
        let active = match self.active.take() {
            Some(active) if active.item_id == item_id => active,
            other => {
                if let Some(active) = other {
                    let step = text_stream_end(active.stream, "", now_ms);
                    if let Some(released) = step.release {
                        out.push(released_change(
                            &active.item_id,
                            active.kind,
                            ActivityStatus::Completed,
                            false,
                            released,
                        ));
                    }
                }
                if text.is_empty() {
                    return;
                }
                ActiveText {
                    item_id,
                    kind,
                    stream: TextStream::default(),
                }
            }
        };
        let step = text_stream_end(active.stream, &text, now_ms);
        if let Some(released) = step.release {
            out.push(released_change(
                &active.item_id,
                active.kind,
                status,
                false,
                released,
            ));
        }
    }

    pub(super) fn quiet_tick(&mut self, now_ms: u64) -> Option<ActivityItemChange> {
        let active = self.active.as_mut()?;
        let step = text_stream_quiet(std::mem::take(&mut active.stream), now_ms);
        active.stream = step.stream;
        let released = step.release?;
        Some(released_change(
            &active.item_id,
            active.kind,
            ActivityStatus::Running,
            true,
            released,
        ))
    }

    pub(super) fn finish(
        &mut self,
        status: ActivityStatus,
        now_ms: u64,
    ) -> Option<ActivityItemChange> {
        let active = self.active.take()?;
        let step = text_stream_end(active.stream, "", now_ms);
        let released = step.release?;
        Some(released_change(
            &active.item_id,
            active.kind,
            status,
            false,
            released,
        ))
    }

    pub(super) fn quiet_deadline_ms(&self) -> Option<u64> {
        self.active.as_ref()?.stream.quiet_deadline_ms()
    }
}

impl WorkerActor {
    pub(super) async fn handle_activity_change(
        &mut self,
        turn: &TurnContext,
        change: ActivityItemChange,
    ) {
        let now_ms = monotonic_ms(&self.config);
        let released = self.streaming_text.on_change(change, now_ms);
        for change in released {
            self.emit_activity(turn, change).await;
        }
    }

    pub(super) async fn handle_quiet_tick(&mut self, turn: &TurnContext) {
        let now_ms = monotonic_ms(&self.config);
        if let Some(change) = self.streaming_text.quiet_tick(now_ms) {
            self.emit_activity(turn, change).await;
        }
    }

    pub(super) fn text_quiet_delay(&self) -> Option<Duration> {
        let deadline_ms = self.streaming_text.quiet_deadline_ms()?;
        let now_ms = monotonic_ms(&self.config);
        Some(Duration::from_millis(deadline_ms.saturating_sub(now_ms)))
    }

    pub(super) async fn flush_held_text(&mut self, turn: &TurnContext, status: ActivityStatus) {
        let now_ms = monotonic_ms(&self.config);
        if let Some(change) = self.streaming_text.finish(status, now_ms) {
            self.emit_activity(turn, change).await;
        }
    }
}

fn passthrough_change(
    item_id: String,
    kind: ActivityKind,
    status: ActivityStatus,
    streaming: bool,
    body: ActivityBody,
) -> Vec<ActivityItemChange> {
    vec![ActivityItemChange {
        item_id,
        kind,
        status,
        streaming,
        body,
    }]
}

fn released_change(
    item_id: &str,
    kind: ActivityKind,
    status: ActivityStatus,
    streaming: bool,
    text: String,
) -> ActivityItemChange {
    ActivityItemChange {
        item_id: item_id.to_string(),
        kind,
        status,
        streaming,
        body: ActivityBody::Text { text },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

    use crate::timestamp::{Clock, ClockError, ServerTime, format_unix_seconds};

    use super::super::super::config::ProviderWorkerConfig;
    use super::super::state::timestamp;
    use super::*;

    const PART_COUNT: usize = 40_000;
    const MILLIS_PER_SECOND: i64 = 1_000;
    const WALL_BEFORE_JUMP_SECS: i64 = 1_798_804_800;
    const WALL_AFTER_JUMP_SECS: i64 = 1_798_801_200;
    const MONO_START_MS: u64 = 1_000;
    const MONO_BEFORE_STEP_MS: u64 = 1_399;
    const MONO_AT_STEP_MS: u64 = 1_400;

    struct JumpClock {
        wall_seconds: AtomicI64,
        mono_ms: AtomicU64,
    }

    impl Clock for JumpClock {
        fn now(&self) -> Result<ServerTime, ClockError> {
            let unix_seconds = self.wall_seconds.load(Ordering::SeqCst);
            let unix_millis = unix_seconds
                .checked_mul(MILLIS_PER_SECOND)
                .ok_or(ClockError)?;
            Ok(ServerTime {
                unix_seconds,
                unix_millis,
                timestamp: format_unix_seconds(unix_seconds)?,
            })
        }

        fn monotonic_ms(&self) -> u64 {
            self.mono_ms.load(Ordering::SeqCst)
        }
    }

    fn text_part(item_id: &str, status: ActivityStatus, text: &str) -> ActivityItemChange {
        ActivityItemChange {
            item_id: item_id.to_string(),
            kind: ActivityKind::Message,
            status,
            streaming: status == ActivityStatus::Running,
            body: ActivityBody::TextPart {
                text: text.to_string(),
            },
        }
    }

    fn extract_text(change: &ActivityItemChange) -> &str {
        match &change.body {
            ActivityBody::Text { text } => text,
            other => panic!("expected text body, got {other:?}"),
        }
    }

    #[test]
    // Owner note on the #431 review: 40,000 small parts wait without a step.
    fn owner_431_40000_small_parts_hold_one_text_without_part_events() {
        let mut text = StreamingText::default();
        let mut releases = Vec::new();
        for _ in 0..PART_COUNT {
            releases.extend(
                text.on_change(text_part("turn-1:item-1", ActivityStatus::Running, "a"), 0),
            );
        }
        assert!(releases.is_empty());
        let finished = text
            .finish(ActivityStatus::Completed, 0)
            .expect("final release");
        assert_eq!(extract_text(&finished).len(), PART_COUNT);
    }

    #[test]
    // Spec 05 B138: an end with no text for an unknown item sends nothing.
    fn b138_empty_end_for_unknown_item_sends_nothing() {
        let mut text = StreamingText::default();
        for status in [
            ActivityStatus::Completed,
            ActivityStatus::Interrupted,
            ActivityStatus::Failed,
        ] {
            let out = text.on_change(text_part("turn-1:unknown", status, ""), 0);
            assert!(out.is_empty());
        }

        let start = text.on_change(
            text_part("turn-1:item-1", ActivityStatus::Running, "Held"),
            0,
        );
        assert!(start.is_empty());
        let unknown_end = text.on_change(
            text_part("turn-1:unknown", ActivityStatus::Completed, ""),
            1,
        );
        assert!(unknown_end.is_empty());

        let known_end =
            text.on_change(text_part("turn-1:item-1", ActivityStatus::Completed, ""), 2);
        assert_eq!(known_end.len(), 1);
        assert_eq!(extract_text(&known_end[0]), "Held");

        let solo = text.on_change(
            text_part("turn-1:unknown", ActivityStatus::Completed, "Solo"),
            3,
        );
        assert_eq!(solo.len(), 1);
        assert_eq!(extract_text(&solo[0]), "Solo");
    }

    #[test]
    // Spec 05 B136 and B137: a backward wall clock jump does not delay the 400 ms step.
    fn b136_clock_jump_back_still_releases_next_step_after_400_ms() {
        let clock = Arc::new(JumpClock {
            wall_seconds: AtomicI64::new(WALL_BEFORE_JUMP_SECS),
            mono_ms: AtomicU64::new(MONO_START_MS),
        });
        let config = ProviderWorkerConfig {
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            ..ProviderWorkerConfig::default()
        };
        let mut text = StreamingText::default();

        let first = text.on_change(
            text_part("turn-1:item-1", ActivityStatus::Running, "One.\n\n"),
            monotonic_ms(&config),
        );
        assert_eq!(first.len(), 1);
        assert_eq!(extract_text(&first[0]), "One.\n\n");
        assert_eq!(timestamp(&config), "2027-01-01T12:00:00Z");

        clock
            .wall_seconds
            .store(WALL_AFTER_JUMP_SECS, Ordering::SeqCst);
        assert_eq!(timestamp(&config), "2027-01-01T11:00:00Z");

        clock.mono_ms.store(MONO_BEFORE_STEP_MS, Ordering::SeqCst);
        let held = text.on_change(
            text_part("turn-1:item-1", ActivityStatus::Running, "Two.\n\n"),
            monotonic_ms(&config),
        );
        assert!(held.is_empty());

        clock.mono_ms.store(MONO_AT_STEP_MS, Ordering::SeqCst);
        let next = text.on_change(
            text_part("turn-1:item-1", ActivityStatus::Running, "More"),
            monotonic_ms(&config),
        );
        assert_eq!(next.len(), 1);
        assert_eq!(extract_text(&next[0]), "One.\n\nTwo.\n\n");
    }
}
