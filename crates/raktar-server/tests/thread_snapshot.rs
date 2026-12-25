mod common;

use std::time::Instant;

use common::TempHome;
use common::catalog::{
    PROJECT_ID, create_thread_with_cursor, expect_frame, open_socket, seed_ready_project,
    socket_pass, test_clock,
};
use common::rig::Rig;
use common::ws::WebSocketClient;
use raktar_client::{ThreadAction, ThreadEvent, ThreadPhase, ThreadView};
use raktar_core::{
    ApprovalRequestEndReason, ApprovalRequestEnded, ApprovalRequestPending, Command, DecisionState,
    DeleteThread, DeliveryChoice, RenameThread, RetireThread, SendMessage, StopThread,
    TurnEndState, TurnEnded, TurnStarted, apply, decide, decide_approval_request_ended,
    decide_approval_request_pending, decide_send_message, decide_stop_thread, decide_turn_ended,
    decide_turn_started, thread_stream,
};
use raktar_messages::{Event, ReadModelChange as CoreChange, VALUE_VERSION, to_text};
use raktar_server::command_task::{CommandHandle, LiveEvent};
use raktar_server::store_task::StoreHandle;
use raktar_store::{
    CommandStatus, CommitRequest, NewEvent, ReadModelChange as StoreChange, StoredEvent, TargetKind,
};
use raktar_wire::{EnvelopeKind, THREAD_DELETED_EVENT, ThreadSnapshot, ThreadUpdate};
use serde_json::{Value, json};

const THREAD_ID: &str = "thread-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const EXPECTED_EVENT_TYPES: [&str; 12] = [
    "thread.renamed",
    "thread.visited",
    "thread.retired",
    "thread.reactivated",
    "thread.deleted",
    "run.created",
    "run.updated",
    "attempt.created",
    "attempt.updated",
    "approval_request.pending",
    "approval_request.ended",
    "activity_item.changed",
];

fn build_commit(command_id: &str, events: &[Event], changes: &[CoreChange]) -> CommitRequest {
    CommitRequest {
        command_id: command_id.to_string(),
        target_kind: TargetKind::Thread,
        target: THREAD_ID.to_string(),
        target_stream: thread_stream(THREAD_ID),
        command_name: "core-test-command".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: events.iter().map(new_event).collect(),
        read_model_changes: changes.iter().map(store_change).collect(),
        queued_actions: Vec::new(),
    }
}

fn new_event(event: &Event) -> NewEvent {
    NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position: i64::try_from(event.stream_position).expect("position fits"),
        event_type: event.event_type.clone(),
        occurred_at: 1,
        run_id: event.run_id.clone(),
        turn_step_id: event.turn_step_id.clone(),
        payload: to_text(event).expect("event text"),
        schema_version: i64::try_from(VALUE_VERSION).expect("version fits"),
    }
}

fn store_change(change: &CoreChange) -> StoreChange {
    match change {
        CoreChange::Put {
            kind,
            key,
            record_text,
            thread_id,
            place,
        } => StoreChange::Put {
            kind: kind.clone(),
            key: key.clone(),
            record_text: record_text.clone(),
            thread_id: thread_id.clone(),
            place: place.map(|value| i64::try_from(value).expect("place fits")),
        },
        CoreChange::Delete { kind, key } => StoreChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

struct SnapshotPoint {
    frame_index: usize,
    snapshot: ThreadSnapshot,
}

struct SnapshotHarness {
    rig: Rig,
    pass: String,
    live: WebSocketClient,
    store: StoreHandle,
    commands: CommandHandle,
    state: DecisionState,
    snapshots: Vec<SnapshotPoint>,
    updates: Vec<ThreadUpdate>,
    now: Instant,
}

impl SnapshotHarness {
    async fn start(name: &str) -> Self {
        let rig = Rig::spawn_in(TempHome::new(name), test_clock())
            .await
            .ready()
            .await;
        seed_ready_project(&rig, PROJECT_ID, "Work").await;
        let created = create_thread_with_cursor(
            &rig.system.handle(),
            "cmd-thread",
            THREAD_ID,
            PROJECT_ID,
            "First",
        )
        .await;
        let pass = socket_pass(&rig);
        let mut live = open_socket(rig.port, &pass);
        subscribe_thread(
            &mut live,
            "live",
            json!({"thread_id": THREAD_ID, "wait_for_marker": true}),
        );
        let snapshot = read_snapshot(&mut live);
        assert_eq!(
            snapshot.cursor,
            u64::try_from(created).expect("cursor fits")
        );
        let state = rig.system.handle().decision_state().await.expect("state");
        let snapshots = vec![SnapshotPoint {
            frame_index: 0,
            snapshot: snapshot.clone(),
        }];
        Self {
            pass,
            store: rig.system.store_handle(),
            commands: rig.system.handle(),
            state,
            live,
            snapshots,
            updates: Vec::new(),
            now: Instant::now(),
            rig,
        }
    }

    async fn commit_parts(
        &mut self,
        command_id: &str,
        events: &[Event],
        changes: &[CoreChange],
    ) -> u64 {
        let request = build_commit(command_id, events, changes);
        let result = self.store.commit(request).await.expect("core commit");
        self.broadcast(events, &result.events);
        for event in events {
            let state = std::mem::take(&mut self.state);
            self.state = apply(state, event).expect("apply core event");
        }
        u64::try_from(result.outcome_sequence).expect("cursor fits")
    }

    fn broadcast(&self, events: &[Event], stored: &[StoredEvent]) {
        for event in events {
            let stored_event = stored
                .iter()
                .find(|row| row.event_id == event.event_id)
                .expect("stored event");
            let mut live = event.clone();
            live.event_sequence = u64::try_from(stored_event.seq).expect("sequence fits");
            assert!(self.commands.broadcast_live_for_test(LiveEvent {
                sequence: stored_event.seq,
                event: live,
            }));
        }
    }

    async fn commit_updates(
        &mut self,
        command_id: &str,
        events: &[Event],
        changes: &[CoreChange],
    ) -> u64 {
        let count = events.len();
        let cursor = self.commit_parts(command_id, events, changes).await;
        for _ in 0..count {
            let frame = expect_frame(&mut self.live);
            assert_eq!(frame.kind, EnvelopeKind::Update);
            self.record_frame(frame);
        }
        cursor
    }

    async fn record_parts(
        &mut self,
        command_id: &str,
        events: &[Event],
        changes: &[CoreChange],
    ) -> u64 {
        let cursor = self.commit_updates(command_id, events, changes).await;
        let snapshot = capture_snapshot(self.rig.port, &self.pass);
        assert_eq!(snapshot.cursor, cursor);
        self.snapshots.push(SnapshotPoint {
            frame_index: self.updates.len(),
            snapshot,
        });
        cursor
    }

    fn record_frame(&mut self, frame: raktar_wire::Envelope) {
        let update: ThreadUpdate = serde_json::from_value(frame.payload).expect("thread update");
        self.updates.push(update);
    }

    fn projection(&self) -> &Value {
        &self.snapshots.last().expect("snapshot").snapshot.projection
    }

    async fn send(&mut self, suffix: &str, text: &str, delivery: DeliveryChoice) -> u64 {
        let command_id = format!("cmd-send-{suffix}");
        let command = SendMessage {
            command_id: command_id.clone(),
            event_id: format!("evt-send-{suffix}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            message_id: format!("message-run-{suffix}"),
            text: text.to_string(),
            delivery,
            run_id: format!("run-{suffix}"),
            attempt_id: format!("attempt-{suffix}"),
            message_id_exists: false,
            open_items: Vec::new(),
        };
        let decision = decide_send_message(&self.state, &command).expect("send message");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn turn_started(&mut self, suffix: &str) -> u64 {
        let command_id = format!("cmd-start-{suffix}");
        let input = TurnStarted {
            command_id: command_id.clone(),
            event_id: format!("evt-start-{suffix}"),
            occurred_at: TIME.to_string(),
            run_id: format!("run-{suffix}"),
            attempt_id: format!("attempt-{suffix}"),
            provider_conversation_id: Some("conversation-1".to_string()),
            steer_attempt_id: None,
            open_items: Vec::new(),
        };
        let decision = decide_turn_started(&self.state, &input).expect("turn started");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn turn_ended(&mut self, suffix: &str) -> u64 {
        let command_id = format!("cmd-end-{suffix}");
        let input = TurnEnded {
            command_id: command_id.clone(),
            event_id: format!("evt-end-{suffix}"),
            occurred_at: TIME.to_string(),
            run_id: format!("run-{suffix}"),
            attempt_id: format!("attempt-{suffix}"),
            state: TurnEndState::Completed,
        };
        let decision = decide_turn_ended(&self.state, &input).expect("turn ended");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn request_pending(&mut self, request_id: &str) -> u64 {
        let command_id = format!("cmd-pending-{request_id}");
        let input = ApprovalRequestPending {
            command_id: command_id.clone(),
            event_id: format!("evt-pending-{request_id}"),
            occurred_at: TIME.to_string(),
            run_id: "run-1".to_string(),
            request_id: request_id.to_string(),
            kind: "command".to_string(),
            detail: "Run the tests".to_string(),
            paths_unknown: false,
            reason: None,
            tool_item_id: None,
        };
        let decision =
            decide_approval_request_pending(&self.state, &input).expect("request pending");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn request_ended(&mut self, request_id: &str) -> u64 {
        let command_id = format!("cmd-ended-{request_id}");
        let input = ApprovalRequestEnded {
            command_id: command_id.clone(),
            event_id: format!("evt-ended-{request_id}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            request_id: request_id.to_string(),
            reason: ApprovalRequestEndReason::Approved,
            previous_row: None,
        };
        let decision = decide_approval_request_ended(&self.state, &input).expect("request ended");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn stop(&mut self, suffix: &str) -> u64 {
        let command_id = format!("cmd-stop-{suffix}");
        let input = StopThread {
            command_id: command_id.clone(),
            event_id: format!("evt-stop-{suffix}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
        };
        let decision = decide_stop_thread(&self.state, &input).expect("stop");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn thread_command(&mut self, command_id: String, command: Command) -> u64 {
        let decision = decide(&self.state, &command).expect("thread command");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }
}

fn subscribe_thread(client: &mut WebSocketClient, id: &str, payload: Value) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "thread", payload);
}

fn read_snapshot(client: &mut WebSocketClient) -> ThreadSnapshot {
    let snapshot_frame = expect_frame(client);
    assert_eq!(snapshot_frame.kind, EnvelopeKind::Snapshot);
    let marker = expect_frame(client);
    assert_eq!(marker.kind, EnvelopeKind::Marker);
    serde_json::from_value(snapshot_frame.payload).expect("thread snapshot")
}

fn capture_snapshot(port: u16, pass: &str) -> ThreadSnapshot {
    let mut client = open_socket(port, pass);
    subscribe_thread(
        &mut client,
        "snap",
        json!({"thread_id": THREAD_ID, "wait_for_marker": true}),
    );
    read_snapshot(&mut client)
}

fn assert_event_types(harness: &SnapshotHarness) {
    for event_type in EXPECTED_EVENT_TYPES {
        assert!(
            harness.updates.iter().any(|update| {
                update
                    .event
                    .as_ref()
                    .and_then(|event| event.get("type"))
                    .and_then(Value::as_str)
                    == Some(event_type)
            }),
            "missing event type {event_type}"
        );
    }
}

fn assert_views_match_final_snapshot(harness: &SnapshotHarness) {
    let final_snapshot = &harness.snapshots.last().expect("final snapshot").snapshot;
    for point in &harness.snapshots {
        let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, harness.now);
        let (mut view, _) = view.apply(ThreadEvent::Snapshot(point.snapshot.clone()), harness.now);
        for update in &harness.updates[point.frame_index..] {
            let (next, action) = view.apply(ThreadEvent::Update(update.clone()), harness.now);
            assert_eq!(action, ThreadAction::None);
            view = next;
        }
        assert_eq!(view.projection(), Some(&final_snapshot.projection));
        assert_eq!(view.cursor(), Some(final_snapshot.cursor));
    }
}

async fn run_first_run(harness: &mut SnapshotHarness) {
    harness
        .send("1", "First message", DeliveryChoice::Automatic)
        .await;
    let projection = harness.projection();
    assert_eq!(projection["runs"][0]["run_id"], "run-1");
    assert_eq!(
        projection["runs"][0]["attempts"][0]["attempt_id"],
        "attempt-1"
    );
    assert_eq!(projection["items"][0]["item_id"], "message-run-1");
    assert_eq!(projection["items"][0]["body"]["maker"], "user");
    harness.turn_started("1").await;
    harness.request_pending("request-1").await;
    harness.request_pending("request-2").await;
    let projection = harness.projection();
    let pending = projection["pending_requests"].as_array().expect("pending");
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0]["request_id"], "request-1");
    assert_eq!(pending[0]["kind"], "command");
    assert_eq!(pending[0]["state"], "pending");
    assert_eq!(pending[0]["answer_state"], "live");
    assert_eq!(pending[1]["request_id"], "request-2");
    harness.request_ended("request-2").await;
    let projection = harness.projection();
    let pending = projection["pending_requests"].as_array().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["request_id"], "request-1");
    harness.request_ended("request-1").await;
    assert!(
        harness.projection()["pending_requests"]
            .as_array()
            .expect("pending")
            .is_empty()
    );
}

async fn run_queued_run(harness: &mut SnapshotHarness) {
    harness
        .send("2", "Queued message", DeliveryChoice::Queue)
        .await;
    let projection = harness.projection();
    let runs = projection["runs"].as_array().expect("runs");
    let queued = runs
        .iter()
        .find(|run| run["run_id"] == "run-2")
        .expect("queued run");
    assert_eq!(queued["status"], "queued");
    assert_eq!(queued["queued_message"]["text"], "Queued message");
    // The two request rows of request-1 and request-2 stay in turn order (12 B13).
    assert_eq!(projection["items"].as_array().expect("items").len(), 3);
    harness.turn_ended("1").await;
    let items = harness.projection()["items"].as_array().expect("items");
    assert_eq!(items.len(), 4);
    assert_eq!(items[3]["item_id"], "message-run-2");
    let runs = harness.projection()["runs"].as_array().expect("runs");
    let started = runs
        .iter()
        .find(|run| run["run_id"] == "run-2")
        .expect("run-2");
    assert_eq!(started["status"], "starting");
    assert!(started.get("queued_message").is_none());
    harness.turn_started("2").await;
    let rename = Command::RenameThread(RenameThread {
        command_id: "cmd-rename-1".to_string(),
        event_id: "evt-rename-1".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
        title: "Renamed".to_string(),
    });
    harness
        .thread_command("cmd-rename-1".to_string(), rename)
        .await;
    assert_eq!(harness.projection()["thread"]["title"], "Renamed");
    harness.turn_ended("2").await;
}

async fn run_retired_run(harness: &mut SnapshotHarness) {
    let retire = Command::RetireThread(RetireThread {
        command_id: "cmd-retire-1".to_string(),
        event_id: "evt-retire-1".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
    });
    harness
        .thread_command("cmd-retire-1".to_string(), retire)
        .await;
    assert_eq!(harness.projection()["thread"]["retired"], true);
    harness
        .send("3", "Back again", DeliveryChoice::Automatic)
        .await;
    assert_eq!(harness.projection()["thread"]["retired"], false);
    harness.stop("1").await;
    assert_eq!(harness.projection()["thread"]["status"], "interrupted");
}

async fn delete_thread_and_check_view(harness: &mut SnapshotHarness) {
    let command_id = "cmd-delete-1";
    let command = Command::DeleteThread(DeleteThread {
        command_id: command_id.to_string(),
        event_id: "evt-delete-1".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
        open_items: Vec::new(),
    });
    let decision = decide(&harness.state, &command).expect("delete");
    harness
        .commit_updates(command_id, &decision.events, &decision.read_model_changes)
        .await;
    let update = harness.updates.last().expect("delete update").clone();
    assert_eq!(
        update
            .event
            .as_ref()
            .and_then(|event| event["type"].as_str()),
        Some(THREAD_DELETED_EVENT)
    );
    let point = harness.snapshots.last().expect("snapshot");
    let (view, _) = ThreadView::new().apply(ThreadEvent::ViewOpened, harness.now);
    let (view, _) = view.apply(ThreadEvent::Snapshot(point.snapshot.clone()), harness.now);
    let (view, action) = view.apply(ThreadEvent::Update(update), harness.now);
    assert_eq!(action, ThreadAction::Unsubscribe);
    assert_eq!(view.phase(), ThreadPhase::Deleted);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_snapshot_and_each_thread_event_match_later_snapshots_at_each_cursor() {
    let mut harness = SnapshotHarness::start("thread-snapshot-events").await;
    run_first_run(&mut harness).await;
    run_queued_run(&mut harness).await;
    run_retired_run(&mut harness).await;
    assert_views_match_final_snapshot(&harness);
    delete_thread_and_check_view(&mut harness).await;
    assert_event_types(&harness);
    harness.rig.shutdown().await;
}
