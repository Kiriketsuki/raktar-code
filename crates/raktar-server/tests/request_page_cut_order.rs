//! Tests proving missing target calls run before older requests within the shared cut limit.

mod common;

use common::WAIT_TIMEOUT;
use common::thread_support::{accepted_create, create_thread, setup_ready};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_MESSAGE,
    APPROVAL_REQUEST_RECORD_KIND, RUN_RECORD_KIND, THREAD_STATUS_COMPLETED,
    approval_request_row_id, thread_stream,
};
use raktar_messages::{
    APPROVAL_ANSWER_STATE_LIVE, APPROVAL_DECISION_APPROVE, APPROVAL_REQUEST_STATE_RESOLVED,
    ActivityItemRecord, ApprovalRequestRecord, RunRecord, Value, record_field, to_text,
};
use raktar_server::command_task::CommandHandle;
use raktar_server::store_task::StoreHandle;
use raktar_server::thread_parts::{
    HistoryPage, PageToken, ThreadProjection, fill_first_page, fill_history_page,
    thread_history_page, thread_projection,
};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, TargetKind};

const PROJECT_ID: &str = "project-1";
const RUN_GAP: u64 = 1_u64 << 32;
const STAMP: &str = "2027-01-01T00:00:00Z";
const ITEM_TYPE_COMMAND: &str = "command";
const ITEM_TYPE_ACTIVITY: &str = "activity";
const FIELD_REQUEST_ID: &str = "request_id";
const FIELD_TOOL_ITEM_ID: &str = "tool_item_id";
const ITEM_BYTES: usize = 16;
const PAIR_LOOKUP_BOUND: usize = 64;
const OLDER_REQUEST_COUNT: u64 = 64;
const CALL_AT_CUT_ID: &str = "call-at-cut";
const REQ_AT_CUT_ID: &str = "req-at-cut";
const HISTORY_RUN_ID: &str = "run-0";
const HISTORY_RUN_ITEMS: u64 = 1_200;
const HISTORY_CALL_INDEX: u64 = 195;
const HISTORY_REQ_INDEX: u64 = 202;
const HISTORY_FIRST_KEPT_INDEX: u64 = 203;
const FIRST_RUN_COUNT: u64 = 9;
const FIRST_RUN_ZERO_ITEMS: u64 = 200;
const FIRST_TAIL_RUN_ITEMS: u64 = 50;
const FIRST_CALL_INDEX: u64 = 95;
const FIRST_REQ_INDEX: u64 = 105;
const FIRST_FIRST_KEPT_INDEX: u64 = 106;

fn ordinal(run: u64, index: u64) -> u64 {
    run * RUN_GAP + index
}

fn base_body(maker: &str, bytes: usize) -> Vec<(String, Value)> {
    vec![
        ("role".to_string(), Value::Text("assistant".to_string())),
        ("maker".to_string(), Value::Text(maker.to_string())),
        ("text".to_string(), Value::Text("x".repeat(bytes))),
        ("created_at".to_string(), Value::Text(STAMP.to_string())),
    ]
}

fn request_body(request_id: &str, target: Option<&str>, bytes: usize) -> Value {
    let mut fields = base_body("agent", bytes);
    fields.push((
        FIELD_REQUEST_ID.to_string(),
        Value::Text(request_id.to_string()),
    ));
    if let Some(target_id) = target {
        fields.push((
            FIELD_TOOL_ITEM_ID.to_string(),
            Value::Text(target_id.to_string()),
        ));
    }
    Value::Record(fields)
}

fn approval_record(request_id: &str) -> ApprovalRequestRecord {
    ApprovalRequestRecord {
        request_id: request_id.to_string(),
        kind: ITEM_TYPE_COMMAND.to_string(),
        state: APPROVAL_REQUEST_STATE_RESOLVED.to_string(),
        approval_decision: Some(APPROVAL_DECISION_APPROVE.to_string()),
        answer_state: APPROVAL_ANSWER_STATE_LIVE.to_string(),
        reason: None,
        created_at: STAMP.to_string(),
        resolved_at: Some(STAMP.to_string()),
    }
}

fn request_id_field(item: &ActivityItemRecord) -> String {
    match record_field(&item.body, FIELD_REQUEST_ID).expect("request id field") {
        Value::Text(text) => text.clone(),
        _ => panic!("request id must be text"),
    }
}

fn make_item(
    tid: &str,
    id: String,
    ord: u64,
    run: Option<&str>,
    kind: &str,
    maker: &str,
    bytes: usize,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: id,
        thread_id: tid.to_string(),
        run_id: run.map(str::to_string),
        attempt_id: None,
        ordinal: ord,
        item_type: kind.to_string(),
        status: "completed".to_string(),
        body: Value::Record(base_body(maker, bytes)),
        updated_at: STAMP.to_string(),
    }
}

fn make_req(
    tid: &str,
    request_id: &str,
    ord: u64,
    run: Option<&str>,
    target: Option<&str>,
    bytes: usize,
) -> ActivityItemRecord {
    let mut entry = make_item(
        tid,
        approval_request_row_id(request_id),
        ord,
        run,
        ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
        "agent",
        0,
    );
    entry.body = request_body(request_id, target, bytes);
    entry
}

fn make_run(tid: &str, run_id: String, ord: u64, start_id: String) -> RunRecord {
    RunRecord {
        run_id,
        thread_id: tid.to_string(),
        ordinal: ord,
        user_message_id: start_id,
        status: THREAD_STATUS_COMPLETED.to_string(),
        current_attempt: None,
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        requested_at: STAMP.to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        steer_when_running: false,
        stop_requested_at: None,
        queued_message: None,
    }
}

fn put(tid: &str, kind: &str, key: &str, text: String, ord: u64) -> ReadModelChange {
    let place = Some(i64::try_from(ord).expect("place fits"));
    ReadModelChange::Put {
        kind: kind.to_string(),
        key: key.to_string(),
        record_text: text,
        thread_id: Some(tid.to_string()),
        place,
    }
}

fn seed_changes(
    tid: &str,
    items: &[ActivityItemRecord],
    runs: &[RunRecord],
) -> Vec<ReadModelChange> {
    let mut changes = Vec::with_capacity(items.len() + runs.len());
    for entry in items {
        let text = to_text(entry).expect("item text");
        changes.push(put(
            tid,
            ACTIVITY_ITEM_RECORD_KIND,
            &entry.item_id,
            text,
            entry.ordinal,
        ));
        if entry.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST {
            let req_id = request_id_field(entry);
            let record_text = to_text(&approval_record(&req_id)).expect("approval text");
            changes.push(put(
                tid,
                APPROVAL_REQUEST_RECORD_KIND,
                &req_id,
                record_text,
                entry.ordinal,
            ));
        }
    }
    for run in runs {
        let text = to_text(run).expect("run text");
        changes.push(put(tid, RUN_RECORD_KIND, &run.run_id, text, run.ordinal));
    }
    changes
}

async fn seed(store: &StoreHandle, tid: &str, items: &[ActivityItemRecord], runs: &[RunRecord]) {
    let event = NewEvent {
        event_id: format!("evt-seed-{tid}"),
        stream: thread_stream(tid),
        stream_position: 2,
        event_type: "thread.renamed".to_string(),
        occurred_at: 1,
        run_id: None,
        turn_step_id: None,
        payload: "rkm1 1 \"x\"".to_string(),
        schema_version: 1,
    };
    let request = CommitRequest {
        command_id: format!("cmd-seed-{tid}"),
        target_kind: TargetKind::Thread,
        target: tid.to_string(),
        target_stream: thread_stream(tid),
        command_name: "seed".to_string(),
        accepted_at: 1,
        status: CommandStatus::Accepted,
        error: None,
        reply_text: None,
        events: vec![event],
        read_model_changes: seed_changes(tid, items, runs),
        queued_actions: Vec::new(),
    };
    tokio::time::timeout(WAIT_TIMEOUT, store.commit(request))
        .await
        .expect("seed timeout")
        .expect("seed commit");
}

async fn new_thread(handle: &CommandHandle, tid: &str) {
    let created = create_thread(handle, &format!("cmd-{tid}"), Some(tid), PROJECT_ID, tid).await;
    accepted_create(&created);
}

async fn read_projection(store: &StoreHandle, tid: &str) -> ThreadProjection {
    tokio::time::timeout(WAIT_TIMEOUT, thread_projection(store, tid))
        .await
        .expect("projection timeout")
        .expect("projection result")
        .expect("thread projection")
}

async fn read_history(store: &StoreHandle, tid: &str, cursor: &PageToken) -> HistoryPage {
    tokio::time::timeout(WAIT_TIMEOUT, thread_history_page(store, tid, Some(cursor)))
        .await
        .expect("history timeout")
        .expect("history page")
}

fn first_oracle(actual: &ThreadProjection, all_items: &[ActivityItemRecord]) -> ThreadProjection {
    fill_first_page(ThreadProjection {
        thread: actual.thread.clone(),
        runs: actual.runs.clone(),
        attempts: actual.attempts.clone(),
        pending_requests: actual.pending_requests.clone(),
        items: all_items.to_vec(),
        has_older_items: false,
        older_page_token: None,
        position: actual.position,
        capability_report: actual.capability_report.clone(),
    })
    .expect("first page oracle")
}

async fn compare_history(
    store: &StoreHandle,
    tid: &str,
    items: &[ActivityItemRecord],
    cursor: &PageToken,
) -> HistoryPage {
    let oracle = fill_history_page(items.to_vec(), cursor).expect("history oracle");
    let actual = read_history(store, tid, cursor).await;
    assert_eq!(actual, oracle);
    actual
}

fn has_id(page: &HistoryPage, item_id: &str) -> bool {
    page.items.iter().any(|entry| entry.item_id == item_id)
}

struct CutPositions {
    call_index: u64,
    req_index: u64,
}

fn run_zero_item_at(
    tid: &str,
    run_id: &str,
    start_id: &str,
    idx: u64,
    cut: &CutPositions,
) -> ActivityItemRecord {
    let ord = ordinal(0, idx);
    let run_ref = Some(run_id);
    if idx > 0 && idx <= OLDER_REQUEST_COUNT {
        let req_id = format!("{tid}-older-req-{idx}");
        return make_req(tid, &req_id, ord, run_ref, None, ITEM_BYTES);
    }
    if idx == cut.req_index {
        return make_req(
            tid,
            REQ_AT_CUT_ID,
            ord,
            run_ref,
            Some(CALL_AT_CUT_ID),
            ITEM_BYTES,
        );
    }
    let (id, kind, maker) = if idx == 0 {
        (start_id.to_string(), ACTIVITY_ITEM_TYPE_MESSAGE, "user")
    } else if idx == cut.call_index {
        (CALL_AT_CUT_ID.to_string(), ITEM_TYPE_COMMAND, "agent")
    } else {
        (format!("{tid}-r0-{idx}"), ITEM_TYPE_ACTIVITY, "agent")
    };
    make_item(tid, id, ord, run_ref, kind, maker, ITEM_BYTES)
}

fn build_history_order_thread(tid: &str) -> (Vec<ActivityItemRecord>, Vec<RunRecord>) {
    let start_id = format!("{tid}-s-0");
    let cut = CutPositions {
        call_index: HISTORY_CALL_INDEX,
        req_index: HISTORY_REQ_INDEX,
    };
    let cap = usize::try_from(HISTORY_RUN_ITEMS).expect("cap fits");
    let mut items = Vec::with_capacity(cap);
    for idx in 0..HISTORY_RUN_ITEMS {
        items.push(run_zero_item_at(tid, HISTORY_RUN_ID, &start_id, idx, &cut));
    }
    let run = make_run(tid, HISTORY_RUN_ID.to_string(), 0, start_id);
    (items, vec![run])
}

fn push_tail_run(
    tid: &str,
    items: &mut Vec<ActivityItemRecord>,
    runs: &mut Vec<RunRecord>,
    run: u64,
) {
    let run_id = format!("run-{run}");
    let start_id = format!("{tid}-s-{run}");
    for idx in 0..FIRST_TAIL_RUN_ITEMS {
        let (id, kind, maker) = if idx == 0 {
            (start_id.clone(), ACTIVITY_ITEM_TYPE_MESSAGE, "user")
        } else {
            (format!("{tid}-r{run}-{idx}"), ITEM_TYPE_ACTIVITY, "agent")
        };
        items.push(make_item(
            tid,
            id,
            ordinal(run, idx),
            Some(&run_id),
            kind,
            maker,
            ITEM_BYTES,
        ));
    }
    runs.push(make_run(tid, run_id, run, start_id));
}

fn build_first_page_order_thread(tid: &str) -> (Vec<ActivityItemRecord>, Vec<RunRecord>) {
    let run_zero_id = "run-0".to_string();
    let start_id = format!("{tid}-s-0");
    let cut = CutPositions {
        call_index: FIRST_CALL_INDEX,
        req_index: FIRST_REQ_INDEX,
    };
    let mut items = Vec::new();
    let mut runs = Vec::new();
    for idx in 0..FIRST_RUN_ZERO_ITEMS {
        items.push(run_zero_item_at(tid, &run_zero_id, &start_id, idx, &cut));
    }
    runs.push(make_run(tid, run_zero_id, 0, start_id));
    for run in 1..FIRST_RUN_COUNT {
        push_tail_run(tid, &mut items, &mut runs, run);
    }
    (items, runs)
}

#[tokio::test]
async fn history_page_fetches_missing_call_before_older_requests_within_limit() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-order-history").await;
    let tid = "history-order-thread";
    new_thread(&handle, tid).await;
    let (items, runs) = build_history_order_thread(tid);
    let store = system.store_handle();
    seed(&store, tid, &items, &runs).await;
    store.reset_thread_row_read_count();

    let cursor = PageToken::from_ordinal(ordinal(0, HISTORY_RUN_ITEMS));
    let page1 = compare_history(&store, tid, &items, &cursor).await;
    assert_eq!(store.point_row_read_count(), PAIR_LOOKUP_BOUND);
    let req_row_id = approval_request_row_id(REQ_AT_CUT_ID);
    assert_eq!(
        page1.items.first().map(|item| item.ordinal),
        Some(ordinal(0, HISTORY_FIRST_KEPT_INDEX))
    );
    assert!(!has_id(&page1, &req_row_id));

    let next_cursor = page1.next_cursor.as_ref().expect("next cursor");
    let page2 = compare_history(&store, tid, &items, next_cursor).await;
    assert!(has_id(&page2, CALL_AT_CUT_ID) && has_id(&page2, &req_row_id));

    drop(handle);
    system.shutdown().await;
}

#[tokio::test]
async fn first_page_fetches_missing_call_before_older_requests_within_limit() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-order-first").await;
    let tid = "first-order-thread";
    new_thread(&handle, tid).await;
    let (items, runs) = build_first_page_order_thread(tid);
    let store = system.store_handle();
    seed(&store, tid, &items, &runs).await;
    store.reset_thread_row_read_count();

    let projection = read_projection(&store, tid).await;
    assert_eq!(store.point_row_read_count(), PAIR_LOOKUP_BOUND);
    assert_eq!(projection, first_oracle(&projection, &items));
    let req_row_id = approval_request_row_id(REQ_AT_CUT_ID);
    assert_eq!(
        projection.items.first().map(|item| item.ordinal),
        Some(ordinal(0, FIRST_FIRST_KEPT_INDEX))
    );
    assert!(
        !projection
            .items
            .iter()
            .any(|item| item.item_id == req_row_id)
    );

    let older_token = projection
        .older_page_token
        .as_ref()
        .expect("older page token");
    let next_page = read_history(&store, tid, older_token).await;
    assert!(has_id(&next_page, CALL_AT_CUT_ID) && has_id(&next_page, &req_row_id));

    drop(handle);
    system.shutdown().await;
}
