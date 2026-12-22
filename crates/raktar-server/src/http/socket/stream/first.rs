//! First frames of a subscription with lazily split snapshots.

use std::collections::VecDeque;

use raktar_wire::{Envelope, SnapshotSplitter, WireFailure};

use super::ERROR_SNAPSHOT_PART;
use crate::logging::COMPONENT;

enum FirstItem {
    Frame(Envelope),
    Split(SnapshotSplitter),
}

pub(in crate::http::socket) struct FirstQueue {
    items: VecDeque<FirstItem>,
    #[cfg(test)]
    fail_split_once: bool,
}

impl FirstQueue {
    pub(in crate::http::socket) fn new() -> Self {
        Self {
            items: VecDeque::new(),
            #[cfg(test)]
            fail_split_once: false,
        }
    }

    pub(in crate::http::socket) fn clear(&mut self) {
        self.items.clear();
    }

    pub(in crate::http::socket) fn push(&mut self, frame: Envelope) {
        self.items.push_back(FirstItem::Frame(frame));
    }

    pub(in crate::http::socket) fn push_snapshot(
        &mut self,
        frame: Envelope,
    ) -> Result<(), WireFailure> {
        match SnapshotSplitter::new(&frame)? {
            Some(splitter) => {
                self.items.push_back(FirstItem::Split(splitter));
                Ok(())
            }
            None => {
                self.push(frame);
                Ok(())
            }
        }
    }

    pub(in crate::http::socket) fn pop_front(&mut self) -> Result<Option<Envelope>, WireFailure> {
        loop {
            let Some(front) = self.items.front() else {
                return Ok(None);
            };
            match front {
                FirstItem::Frame(_) => {
                    let Some(FirstItem::Frame(frame)) = self.items.pop_front() else {
                        return Ok(None);
                    };
                    return Ok(Some(frame));
                }
                FirstItem::Split(_) => match self.pop_split_part() {
                    Ok(Some(frame)) => return Ok(Some(frame)),
                    Ok(None) => {}
                    Err(error) => {
                        log_split_error(error);
                        return Err(error);
                    }
                },
            }
        }
    }

    fn pop_split_part(&mut self) -> Result<Option<Envelope>, WireFailure> {
        #[cfg(test)]
        if self.fail_split_once {
            self.fail_split_once = false;
            self.items.pop_front();
            return Err(WireFailure::InvalidEnvelope);
        }
        let next = match self.items.front_mut() {
            Some(FirstItem::Split(splitter)) => splitter.next_part(),
            _ => return Ok(None),
        };
        match next {
            Ok(Some(part)) => Ok(Some(part)),
            Ok(None) => {
                self.items.pop_front();
                Ok(None)
            }
            Err(error) => {
                self.items.pop_front();
                Err(error)
            }
        }
    }

    #[cfg(test)]
    pub(in crate::http::socket) fn fail_next_split_part(&mut self) {
        self.fail_split_once = true;
    }

    #[cfg(test)]
    pub(in crate::http::socket) fn queued_frames(&self) -> usize {
        self.items
            .iter()
            .filter(|item| matches!(item, FirstItem::Frame(_)))
            .count()
    }
}

fn log_split_error(error: WireFailure) {
    tracing::error!(
        component = COMPONENT,
        event = "snapshot_part_build_failed",
        error_tag = error.tag().as_str(),
        message = ERROR_SNAPSHOT_PART
    );
}

#[cfg(test)]
mod tests {
    use raktar_wire::{
        CatalogSnapshot, EnvelopeKind, MAX_SOCKET_FRAME_BYTES, SnapshotSplitter, encode_socket,
        snapshot_part_from_payload,
    };
    use serde_json::json;

    use super::FirstQueue;
    use crate::http::socket::stream::catalog::catalog_snapshot_envelope;

    const SUBSCRIPTION_ID: &str = "sub";
    const LARGE_TITLE_BYTES: usize = 100 * 1024;
    const LARGE_PROJECTS: usize = 96;

    fn large_snapshot() -> CatalogSnapshot {
        let title = "p".repeat(LARGE_TITLE_BYTES);
        let projects = (0..LARGE_PROJECTS)
            .map(|index| json!({"id": format!("project-{index}"), "title": title}))
            .collect();
        CatalogSnapshot {
            cursor: 4,
            projects,
            threads: Vec::new(),
            retired_threads: Vec::new(),
        }
    }

    #[test]
    fn a42_b184_small_snapshot_stays_one_frame() {
        let snapshot = CatalogSnapshot {
            cursor: 2,
            projects: vec![json!({"id": "project-1", "title": "One"})],
            threads: Vec::new(),
            retired_threads: Vec::new(),
        };
        let envelope =
            catalog_snapshot_envelope(SUBSCRIPTION_ID, &snapshot).expect("snapshot frame");
        let mut queue = FirstQueue::new();
        queue
            .push_snapshot(envelope.clone())
            .expect("queue snapshot");
        assert_eq!(queue.queued_frames(), 1);
        let frame = queue
            .pop_front()
            .expect("pop single")
            .expect("single frame");
        assert_eq!(frame, envelope);
        assert!(
            snapshot_part_from_payload(&frame.payload)
                .expect("payload")
                .is_none()
        );
        assert!(queue.pop_front().expect("pop empty").is_none());
    }

    #[test]
    fn a42_b193_split_snapshot_builds_one_part_per_take() {
        let snapshot = large_snapshot();
        let envelope =
            catalog_snapshot_envelope(SUBSCRIPTION_ID, &snapshot).expect("snapshot frame");
        assert!(
            SnapshotSplitter::new(&envelope)
                .expect("split check")
                .is_some()
        );
        let mut queue = FirstQueue::new();
        queue.push_snapshot(envelope).expect("queue snapshot");
        assert_eq!(queue.queued_frames(), 0);
        assert_eq!(queue.items.len(), 1);

        let mut expected_index = 0_u32;
        let mut expected_count = None;
        loop {
            assert_eq!(queue.queued_frames(), 0);
            let Some(frame) = queue.pop_front().expect("pop part") else {
                break;
            };
            let part = snapshot_part_from_payload(&frame.payload)
                .expect("part payload")
                .expect("split part");
            assert_eq!(part.index, expected_index);
            assert_eq!(part.count, *expected_count.get_or_insert(part.count));
            assert!(part.count >= 2);
            assert_eq!(frame.kind, EnvelopeKind::Snapshot);
            assert_eq!(frame.id.as_deref(), Some(SUBSCRIPTION_ID));
            assert_eq!(frame.name, "catalog");
            assert!(encode_socket(&frame).expect("part fits").len() <= MAX_SOCKET_FRAME_BYTES);
            assert_eq!(queue.queued_frames(), 0);
            expected_index += 1;
        }
        assert_eq!(expected_index, expected_count.expect("part count"));
        assert!(queue.pop_front().expect("pop empty").is_none());
    }
}
