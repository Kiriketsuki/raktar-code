use std::time::Duration;

use raktar_core::{TextStream, text_stream_end, text_stream_push, text_stream_quiet};
use raktar_provider_acp::{ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus};

use super::super::data::TurnContext;
use super::WorkerActor;
use super::state::timestamp_ms;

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
        let mut out = Vec::new();
        let different_item = matches!(&self.active, Some(active) if active.item_id != item_id);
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
        let now_ms = timestamp_ms(&self.config);
        let released = self.streaming_text.on_change(change, now_ms);
        for change in released {
            self.emit_activity(turn, change).await;
        }
    }

    pub(super) async fn handle_quiet_tick(&mut self, turn: &TurnContext) {
        let now_ms = timestamp_ms(&self.config);
        if let Some(change) = self.streaming_text.quiet_tick(now_ms) {
            self.emit_activity(turn, change).await;
        }
    }

    pub(super) fn text_quiet_delay(&self) -> Option<Duration> {
        let deadline_ms = self.streaming_text.quiet_deadline_ms()?;
        let now_ms = timestamp_ms(&self.config);
        Some(Duration::from_millis(deadline_ms.saturating_sub(now_ms)))
    }

    pub(super) async fn flush_held_text(&mut self, turn: &TurnContext, status: ActivityStatus) {
        let now_ms = timestamp_ms(&self.config);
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
    use super::*;

    const PART_COUNT: usize = 40_000;

    #[test]
    // Owner note on the #431 review: 40,000 small parts wait without a step.
    fn owner_431_40000_small_parts_hold_one_text_without_part_events() {
        let mut text = StreamingText::default();
        let mut releases = Vec::new();
        for _ in 0..PART_COUNT {
            let change = ActivityItemChange {
                item_id: "turn-1:item-1".to_string(),
                kind: ActivityKind::Message,
                status: ActivityStatus::Running,
                streaming: true,
                body: ActivityBody::TextPart {
                    text: "a".to_string(),
                },
            };
            releases.extend(text.on_change(change, 0));
        }
        assert!(releases.is_empty());
        let finished = text
            .finish(ActivityStatus::Completed, 0)
            .expect("final release");
        match finished.body {
            ActivityBody::Text { text } => assert_eq!(text.len(), PART_COUNT),
            other => panic!("expected full text, got {other:?}"),
        }
    }
}
