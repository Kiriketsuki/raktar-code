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
    ApprovalRequestEnded, ApprovalRequestPending, Command, DecisionState, DeleteThread,
    DeliveryChoice, RenameThread, RetireThread, RunDecision, SendMessage, StopThread, TurnEndState,
    TurnEnded, TurnStarted, apply, decide, decide_approval_request_ended,
    decide_approval_request_pending, decide_send_message, decide_stop_thread, decide_turn_ended,
    decide_turn_started, thread_stream,
};
use raktar_messages::{
    ApprovalRequestOutcome, Event, ReadModelChange as CoreChange, VALUE_VERSION, to_text,
};
use raktar_server::command_task::{CommandHandle, LiveEvent};
use raktar_server::store_task::StoreHandle;
use raktar_store::{
    CommandStatus, CommitRequest, NewEvent, ReadModelChange as StoreChange, StoredEvent, TargetKind,
};
use raktar_wire::{EnvelopeKind, THREAD_DELETED_EVENT, ThreadSnapshot, ThreadUpdate};
use serde_json::{Value, json};

const THREAD_ID: &str = "thread-1";
const TIME: &str = "2027-01-01T00:00:00Z";
const EXPECTED_EVENT_TYPES: [&str; 11] = [
    "thread.renamed",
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

struct Conversation {
    store: StoreHandle,
    commands: CommandHandle,
    state: DecisionState,
}

impl Conversation {
    fn new(store: StoreHandle, commands: CommandHandle, state: DecisionState) -> Self {
        Self {
            store,
            commands,
            state,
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
            let delivered = self.commands.broadcast_live_for_test(LiveEvent {
                sequence: stored_event.seq,
                event: live,
            });
            assert!(delivered);
        }
    }
}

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
    cursor: u64,
    frame_index: usize,
    snapshot: ThreadSnapshot,
}

struct SnapshotHarness {
    rig: Rig,
    pass: String,
    live: WebSocketClient,
    conversation: Conversation,
    snapshots: Vec<SnapshotPoint>,
    updates: Vec<ThreadUpdate>,
    event_types: Vec<String>,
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
        let (snapshot, cursor) = read_snapshot(&mut live);
        assert_eq!(cursor, u64::try_from(created).expect("cursor fits"));
        let state = rig.system.handle().decision_state().await.expect("state");
        let conversation = Conversation::new(rig.system.store_handle(), rig.system.handle(), state);
        let snapshots = vec![SnapshotPoint {
            cursor,
            frame_index: 0,
            snapshot,
        }];
        Self {
            rig,
            pass,
            live,
            conversation,
            snapshots,
            updates: Vec::new(),
            event_types: Vec::new(),
            now: Instant::now(),
        }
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
            cursor,
            frame_index: self.updates.len(),
            snapshot,
        });
        cursor
    }

    async fn commit_updates(
        &mut self,
        command_id: &str,
        events: &[Event],
        changes: &[CoreChange],
    ) -> u64 {
        let count = events.len();
        let cursor = self
            .conversation
            .commit_parts(command_id, events, changes)
            .await;
        for _ in 0..count {
            let frame = expect_frame(&mut self.live);
            assert_eq!(frame.kind, EnvelopeKind::Update);
            self.record_frame(frame);
        }
        cursor
    }

    fn record_frame(&mut self, frame: raktar_wire::Envelope) {
        let event_type = frame.payload["event"]["type"]
            .as_str()
            .expect("event type")
            .to_string();
        self.event_types.push(event_type);
        let update: ThreadUpdate = serde_json::from_value(frame.payload).expect("thread update");
        self.updates.push(update);
    }

    fn projection(&self) -> &Value {
        &self.snapshots.last().expect("snapshot").snapshot.projection
    }

    async fn send(
        &mut self,
        label: &str,
        run_id: &str,
        attempt_id: &str,
        text: &str,
        delivery: DeliveryChoice,
    ) -> u64 {
        let command_id = format!("cmd-{label}");
        let command = SendMessage {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            message_id: format!("message-{run_id}"),
            text: text.to_string(),
            delivery,
            run_id: run_id.to_string(),
            attempt_id: attempt_id.to_string(),
        };
        let decision =
            decide_send_message(&self.conversation.state, &command).expect("send message");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn turn_started(&mut self, label: &str, run_id: &str, attempt_id: &str) -> u64 {
        let command_id = format!("cmd-{label}");
        let input = TurnStarted {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            run_id: run_id.to_string(),
            attempt_id: attempt_id.to_string(),
            provider_conversation_id: Some("conversation-1".to_string()),
        };
        let decision = decide_turn_started(&self.conversation.state, &input).expect("turn started");
        self.record_decision(command_id, decision).await
    }

    async fn turn_ended(
        &mut self,
        label: &str,
        run_id: &str,
        attempt_id: &str,
        state: TurnEndState,
    ) -> u64 {
        let command_id = format!("cmd-{label}");
        let input = TurnEnded {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            run_id: run_id.to_string(),
            attempt_id: attempt_id.to_string(),
            state,
        };
        let decision = decide_turn_ended(&self.conversation.state, &input).expect("turn ended");
        self.record_decision(command_id, decision).await
    }

    async fn request_pending(&mut self, label: &str, run_id: &str, request_id: &str) -> u64 {
        let command_id = format!("cmd-{label}");
        let input = ApprovalRequestPending {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            run_id: run_id.to_string(),
            request_id: request_id.to_string(),
            kind: "command".to_string(),
        };
        let decision = decide_approval_request_pending(&self.conversation.state, &input)
            .expect("request pending");
        self.record_decision(command_id, decision).await
    }

    async fn request_ended(&mut self, label: &str, request_id: &str) -> u64 {
        let command_id = format!("cmd-{label}");
        let input = ApprovalRequestEnded {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            request_id: request_id.to_string(),
            outcome: ApprovalRequestOutcome::Resolved,
        };
        let decision =
            decide_approval_request_ended(&self.conversation.state, &input).expect("request ended");
        self.record_decision(command_id, decision).await
    }

    async fn stop(&mut self, label: &str) -> u64 {
        let command_id = format!("cmd-{label}");
        let input = StopThread {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
        };
        let decision = decide_stop_thread(&self.conversation.state, &input).expect("stop");
        self.record_decision(command_id, decision).await
    }

    async fn rename(&mut self, label: &str, title: &str) -> u64 {
        let command_id = format!("cmd-{label}");
        let command = Command::RenameThread(RenameThread {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
            title: title.to_string(),
        });
        self.record_thread_command(command_id, command).await
    }

    async fn retire(&mut self, label: &str) -> u64 {
        let command_id = format!("cmd-{label}");
        let command = Command::RetireThread(RetireThread {
            command_id: command_id.clone(),
            event_id: format!("evt-{label}"),
            occurred_at: TIME.to_string(),
            thread_id: THREAD_ID.to_string(),
        });
        self.record_thread_command(command_id, command).await
    }

    async fn record_decision(&mut self, command_id: String, decision: RunDecision) -> u64 {
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }

    async fn record_thread_command(&mut self, command_id: String, command: Command) -> u64 {
        let decision = decide(&self.conversation.state, &command).expect("thread command");
        self.record_parts(&command_id, &decision.events, &decision.read_model_changes)
            .await
    }
}

fn subscribe_thread(client: &mut WebSocketClient, id: &str, payload: Value) {
    client.send_envelope(EnvelopeKind::Subscribe, Some(id), "thread", payload);
}

fn read_snapshot(client: &mut WebSocketClient) -> (ThreadSnapshot, u64) {
    let snapshot_frame = expect_frame(client);
    assert_eq!(snapshot_frame.kind, EnvelopeKind::Snapshot);
    let marker = expect_frame(client);
    assert_eq!(marker.kind, EnvelopeKind::Marker);
    let snapshot: ThreadSnapshot =
        serde_json::from_value(snapshot_frame.payload).expect("thread snapshot");
    let cursor = snapshot.cursor;
    (snapshot, cursor)
}

fn capture_snapshot(port: u16, pass: &str) -> ThreadSnapshot {
    let mut client = open_socket(port, pass);
    subscribe_thread(
        &mut client,
        "snap",
        json!({"thread_id": THREAD_ID, "wait_for_marker": true}),
    );
    read_snapshot(&mut client).0
}

fn assert_initial_snapshot(harness: &SnapshotHarness) {
    let projection = harness.projection();
    assert_eq!(projection["thread"]["thread_id"], THREAD_ID);
    assert_eq!(projection["runs"], json!([]));
    assert_eq!(projection["items"], json!([]));
    assert_eq!(projection["pending_requests"], json!([]));
}

fn assert_first_run_snapshot(harness: &SnapshotHarness) {
    let projection = harness.projection();
    assert_eq!(projection["runs"][0]["run_id"], "run-1");
    assert_eq!(
        projection["runs"][0]["attempts"][0]["attempt_id"],
        "attempt-1"
    );
    assert_eq!(projection["items"][0]["item_id"], "message-run-1");
    assert_eq!(projection["items"][0]["body"]["maker"], "user");
}

fn assert_pending_snapshot(harness: &SnapshotHarness) {
    let projection = harness.projection();
    assert_eq!(projection["pending_requests"][0]["request_id"], "request-1");
    assert_eq!(projection["pending_requests"][0]["kind"], "command");
}

fn assert_queued_snapshot(harness: &SnapshotHarness) {
    let projection = harness.projection();
    let runs = projection["runs"].as_array().expect("runs");
    let queued = runs
        .iter()
        .find(|run| run["run_id"] == "run-2")
        .expect("queued run");
    assert_eq!(queued["status"], "queued");
    assert_eq!(queued["queued_message"]["text"], "Queued message");
    assert_eq!(queued["queued_message"]["maker"], "user");
    assert_eq!(projection["items"].as_array().expect("items").len(), 1);
}

fn assert_started_queue_snapshot(harness: &SnapshotHarness) {
    let projection = harness.projection();
    let items = projection["items"].as_array().expect("items");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["item_id"], "message-run-1");
    assert_eq!(items[1]["item_id"], "message-run-2");
    let runs = projection["runs"].as_array().expect("runs");
    let started = runs
        .iter()
        .find(|run| run["run_id"] == "run-2")
        .expect("started run");
    assert_eq!(started["status"], "starting");
    assert!(started.get("queued_message").is_none());
}

fn assert_event_types(harness: &SnapshotHarness) {
    for event_type in EXPECTED_EVENT_TYPES {
        assert!(
            harness.event_types.iter().any(|seen| seen == event_type),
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
        assert_eq!(
            view.older_page_token(),
            final_snapshot.older_page_token.as_deref()
        );
        assert_eq!(
            view.has_older_items(),
            final_snapshot.has_older_items.unwrap_or(false)
        );
    }
}

async fn run_first_run(harness: &mut SnapshotHarness) {
    harness
        .send(
            "send-1",
            "run-1",
            "attempt-1",
            "First message",
            DeliveryChoice::Automatic,
        )
        .await;
    assert_first_run_snapshot(harness);
    harness.turn_started("start-1", "run-1", "attempt-1").await;
    harness
        .request_pending("pending-1", "run-1", "request-1")
        .await;
    assert_pending_snapshot(harness);
    harness.request_ended("ended-1", "request-1").await;
}

async fn run_queued_run(harness: &mut SnapshotHarness) {
    harness
        .send(
            "send-2",
            "run-2",
            "attempt-2",
            "Queued message",
            DeliveryChoice::Queue,
        )
        .await;
    assert_queued_snapshot(harness);
    harness
        .turn_ended("end-1", "run-1", "attempt-1", TurnEndState::Completed)
        .await;
    assert_started_queue_snapshot(harness);
    harness.turn_started("start-2", "run-2", "attempt-2").await;
    harness.rename("rename-1", "Renamed").await;
    assert_eq!(harness.projection()["thread"]["title"], "Renamed");
    harness
        .turn_ended("end-2", "run-2", "attempt-2", TurnEndState::Completed)
        .await;
}

async fn run_retired_run(harness: &mut SnapshotHarness) {
    harness.retire("retire-1").await;
    assert_eq!(harness.projection()["thread"]["retired"], true);
    harness
        .send(
            "send-3",
            "run-3",
            "attempt-3",
            "Back again",
            DeliveryChoice::Automatic,
        )
        .await;
    assert_eq!(harness.projection()["thread"]["retired"], false);
    let cursor = harness.stop("stop-1").await;
    assert_eq!(harness.projection()["thread"]["status"], "interrupted");
    assert!(cursor > harness.snapshots[0].cursor);
}

async fn delete_thread_and_check_view(harness: &mut SnapshotHarness) {
    let command_id = "cmd-delete-1";
    let command = Command::DeleteThread(DeleteThread {
        command_id: command_id.to_string(),
        event_id: "evt-delete-1".to_string(),
        occurred_at: TIME.to_string(),
        thread_id: THREAD_ID.to_string(),
    });
    let decision = decide(&harness.conversation.state, &command).expect("delete");
    let cursor = harness
        .commit_updates(command_id, &decision.events, &decision.read_model_changes)
        .await;
    let update = harness.updates.last().expect("delete update").clone();
    assert_eq!(update.cursor, cursor);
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
    assert!(view.projection().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_snapshot_and_each_thread_event_match_later_snapshots_at_each_cursor() {
    let mut harness = SnapshotHarness::start("thread-snapshot-events").await;
    assert_initial_snapshot(&harness);
    run_first_run(&mut harness).await;
    run_queued_run(&mut harness).await;
    run_retired_run(&mut harness).await;
    assert_views_match_final_snapshot(&harness);
    delete_thread_and_check_view(&mut harness).await;
    assert_event_types(&harness);
    harness.rig.shutdown().await;
}
