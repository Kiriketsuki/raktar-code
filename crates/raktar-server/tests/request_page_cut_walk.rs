mod common;

use std::collections::{HashMap, HashSet};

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
    HistoryPage, PageToken, ThreadProjection, activity_item_json, fill_first_page,
    fill_history_page, thread_history_page, thread_projection,
};
use raktar_store::{CommandStatus, CommitRequest, NewEvent, ReadModelChange, TargetKind};

const PROJECT_ID: &str = "project-1";
const RUN_GAP: u64 = 1_u64 << 32;
const STAMP: &str = "2027-01-01T00:00:00Z";
const ITEM_TYPE_COMMAND: &str = "command";
const ITEM_TYPE_ACTIVITY: &str = "activity";
const FIELD_REQUEST_ID: &str = "request_id";
const FIELD_TOOL_ITEM_ID: &str = "tool_item_id";
const FIRST_PAGE_ITEM_LIMIT: usize = 500;
const FIRST_PAGE_BYTE_LIMIT: usize = 512 * 1024;
const HISTORY_PAGE_ITEM_LIMIT: usize = 1_000;
const HISTORY_PAGE_BYTE_LIMIT: usize = 2 * 1024 * 1024;
const SMALL_BYTES: usize = 8;
const OVERSIZE_BYTES: usize = 1_500_000;
const LONG_WALK_ITEMS: u64 = 1_250;
const NEWEST_WALK_ITEMS: u64 = 600;
const WALK_PAGE_GUARD: usize = 32;

struct WalkThread {
    items: Vec<ActivityItemRecord>,
    runs: Vec<RunRecord>,
    valid_pairs: Vec<(String, String)>,
    oversize_pair: (String, String),
}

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

fn make_run(tid: &str, run_id: String, ord: u64, start_id: String, status: &str) -> RunRecord {
    RunRecord {
        run_id,
        thread_id: tid.to_string(),
        ordinal: ord,
        user_message_id: start_id,
        status: status.to_string(),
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

fn set_req(items: &mut [ActivityItemRecord], ord: u64, request_id: &str, target: Option<&str>) {
    let slot = items.iter_mut().find(|e| e.ordinal == ord).expect("slot");
    slot.item_id = approval_request_row_id(request_id);
    slot.item_type = ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST.to_string();
    slot.body = request_body(request_id, target, SMALL_BYTES);
}

fn set_cmd(items: &mut [ActivityItemRecord], ord: u64, id: &str) {
    let slot = items.iter_mut().find(|e| e.ordinal == ord).expect("slot");
    slot.item_id = id.to_string();
    slot.item_type = ITEM_TYPE_COMMAND.to_string();
    slot.body = Value::Record(base_body("agent", SMALL_BYTES));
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
            let request_id = request_id_field(entry);
            let record = approval_record(&request_id);
            let record_text = to_text(&record).expect("approval text");
            changes.push(put(
                tid,
                APPROVAL_REQUEST_RECORD_KIND,
                &request_id,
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
    let cmd_id = format!("cmd-create-{tid}");
    let created = create_thread(handle, &cmd_id, Some(tid), PROJECT_ID, tid).await;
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
    visible: &[ActivityItemRecord],
    cursor: &PageToken,
) -> HistoryPage {
    let oracle = fill_history_page(visible.to_vec(), cursor).expect("history oracle");
    let actual = read_history(store, tid, cursor).await;
    assert_eq!(actual, oracle);
    actual
}

fn page_json_bytes(items: &[ActivityItemRecord]) -> usize {
    items
        .iter()
        .map(|entry| {
            let value = activity_item_json(entry).expect("item json");
            serde_json::to_vec(&value).expect("item bytes").len()
        })
        .sum()
}

fn assert_oldest_first(items: &[ActivityItemRecord]) {
    assert!(!items.is_empty());
    assert!(
        items
            .windows(2)
            .all(|pair| pair[0].ordinal < pair[1].ordinal)
    );
}

fn push_run(
    tid: &str,
    items: &mut Vec<ActivityItemRecord>,
    runs: &mut Vec<RunRecord>,
    run: u64,
    count: u64,
    start_maker: &str,
    status: &str,
) {
    let (run_id, start_id) = (format!("{tid}-run-{run}"), format!("{tid}-s-{run}"));
    for index in 0..count {
        let (id, kind, maker) = if index == 0 {
            (start_id.clone(), ACTIVITY_ITEM_TYPE_MESSAGE, start_maker)
        } else {
            (format!("{tid}-r{run}-{index}"), ITEM_TYPE_ACTIVITY, "agent")
        };
        let ord = ordinal(run, index);
        items.push(make_item(
            tid,
            id,
            ord,
            Some(&run_id),
            kind,
            maker,
            SMALL_BYTES,
        ));
    }
    runs.push(make_run(tid, run_id, run, start_id, status));
}

fn add_pair(
    tid: &str,
    items: &mut [ActivityItemRecord],
    pairs: &mut Vec<(String, String)>,
    tag: &str,
    req_ord: u64,
    call_ord: u64,
) {
    let req_id = format!("{tid}-req-{tag}");
    let call_id = format!("{tid}-call-{tag}");
    set_req(items, req_ord, &req_id, Some(&call_id));
    set_cmd(items, call_ord, &call_id);
    pairs.push((approval_request_row_id(&req_id), call_id));
}

fn add_long_run_pairs(
    tid: &str,
    items: &mut [ActivityItemRecord],
    pairs: &mut Vec<(String, String)>,
) {
    let specs = [
        ("rfc", 246_u64, 252_u64),
        ("cfr", 254, 244),
        ("x1", 240, 256),
        ("x2", 250, 260),
    ];
    for (tag, req_i, call_i) in specs {
        add_pair(
            tid,
            items,
            pairs,
            tag,
            ordinal(206, req_i),
            ordinal(206, call_i),
        );
    }
}

fn add_long_run_extras(
    tid: &str,
    items: &mut [ActivityItemRecord],
    pairs: &mut Vec<(String, String)>,
) {
    let call = format!("{tid}-call-shared");
    let req_a = format!("{tid}-req-shared-a");
    let req_b = format!("{tid}-req-shared-b");
    set_req(items, ordinal(206, 242), &req_a, Some(&call));
    set_req(items, ordinal(206, 258), &req_b, Some(&call));
    set_cmd(items, ordinal(206, 262), &call);
    pairs.push((approval_request_row_id(&req_a), call.clone()));
    pairs.push((approval_request_row_id(&req_b), call));
    set_req(items, ordinal(206, 248), &format!("{tid}-req-none"), None);
    set_req(
        items,
        ordinal(206, 249),
        &format!("{tid}-req-blank"),
        Some("   "),
    );
    set_req(
        items,
        ordinal(206, 255),
        &format!("{tid}-req-miss"),
        Some("no-such-call"),
    );
}

fn add_same_run_cut_pairs(
    tid: &str,
    items: &mut [ActivityItemRecord],
    pairs: &mut Vec<(String, String)>,
) {
    // Pairs stay inside one run across first-page and history cuts.
    let specs = [
        ("p1-rfc", ordinal(210, 522), ordinal(210, 528)),
        ("p1-cfr", ordinal(210, 530), ordinal(210, 521)),
        ("p500-rfc", ordinal(210, 96), ordinal(210, 104)),
        ("p500-cfr", ordinal(210, 106), ordinal(210, 98)),
        ("r18-rfc", ordinal(18, 1), ordinal(18, 5)),
    ];
    for (tag, req_ord, call_ord) in specs {
        add_pair(tid, items, pairs, tag, req_ord, call_ord);
    }
}

fn push_oversize_walk_run(
    tid: &str,
    items: &mut Vec<ActivityItemRecord>,
    runs: &mut Vec<RunRecord>,
) -> (String, String) {
    let (r207, s207) = (format!("{tid}-run-207"), format!("{tid}-s-207"));
    let (big_req, big_call) = (format!("{tid}-big-req"), format!("{tid}-big-call"));
    let s_item = make_item(
        tid,
        s207.clone(),
        ordinal(207, 0),
        Some(&r207),
        ACTIVITY_ITEM_TYPE_MESSAGE,
        "user",
        0,
    );
    let r_item = make_req(
        tid,
        &big_req,
        ordinal(207, 1),
        Some(&r207),
        Some(&big_call),
        OVERSIZE_BYTES,
    );
    let c_item = make_item(
        tid,
        big_call.clone(),
        ordinal(207, 2),
        Some(&r207),
        ITEM_TYPE_COMMAND,
        "agent",
        OVERSIZE_BYTES,
    );
    items.extend([s_item, r_item, c_item]);
    runs.push(make_run(tid, r207, 207, s207, THREAD_STATUS_COMPLETED));
    (approval_request_row_id(&big_req), big_call)
}

fn build_walk_thread(tid: &str) -> WalkThread {
    let (mut items, mut runs, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
    let done = THREAD_STATUS_COMPLETED;
    push_run(tid, &mut items, &mut runs, 0, 50, "user", done);
    for run in 1..=45_u64 {
        push_run(tid, &mut items, &mut runs, run, 15, "user", done);
    }
    for run in 46..=205_u64 {
        push_run(tid, &mut items, &mut runs, run, 2, "agent", done);
    }
    push_run(
        tid,
        &mut items,
        &mut runs,
        206,
        LONG_WALK_ITEMS,
        "user",
        done,
    );
    let oversize_pair = push_oversize_walk_run(tid, &mut items, &mut runs);
    push_run(tid, &mut items, &mut runs, 208, 300, "user", done);
    push_run(tid, &mut items, &mut runs, 209, 30, "user", done);
    push_run(
        tid,
        &mut items,
        &mut runs,
        210,
        NEWEST_WALK_ITEMS,
        "user",
        done,
    );
    add_same_run_cut_pairs(tid, &mut items, &mut pairs);
    add_long_run_pairs(tid, &mut items, &mut pairs);
    add_long_run_extras(tid, &mut items, &mut pairs);
    WalkThread {
        items,
        runs,
        valid_pairs: pairs,
        oversize_pair,
    }
}

fn record_page(items: &[ActivityItemRecord], page_idx: usize, map: &mut HashMap<String, usize>) {
    for entry in items {
        let prev = map.insert(entry.item_id.clone(), page_idx);
        assert_eq!(prev, None, "duplicate item {}", entry.item_id);
    }
}

#[tokio::test]
async fn walking_all_pages_of_long_thread_preserves_every_item_once_and_keeps_pairs_together() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-walk").await;
    let tid = "walk-thread";
    new_thread(&handle, tid).await;
    let data = build_walk_thread(tid);
    let store = system.store_handle();
    seed(&store, tid, &data.items, &data.runs).await;
    let first = read_projection(&store, tid).await;
    assert_eq!(first, first_oracle(&first, &data.items));
    assert_oldest_first(&first.items);
    assert!(first.items.len() <= FIRST_PAGE_ITEM_LIMIT);
    assert!(first.items.len() == 1 || page_json_bytes(&first.items) <= FIRST_PAGE_BYTE_LIMIT);
    let mut pages = vec![first.items.clone()];
    let mut page_of = HashMap::new();
    record_page(&first.items, 0, &mut page_of);
    let mut cursor = first.older_page_token;
    while let Some(token) = cursor {
        let page = compare_history(&store, tid, &data.items, &token).await;
        assert_oldest_first(&page.items);
        assert!(page.items.len() <= HISTORY_PAGE_ITEM_LIMIT);
        assert!(page.items.len() == 1 || page_json_bytes(&page.items) <= HISTORY_PAGE_BYTE_LIMIT);
        assert_eq!(page.has_older_items, page.next_cursor.is_some());
        record_page(&page.items, pages.len(), &mut page_of);
        cursor = page.next_cursor;
        pages.push(page.items);
        assert!(pages.len() <= WALK_PAGE_GUARD);
    }
    pages.reverse();
    let rebuilt: Vec<ActivityItemRecord> = pages.into_iter().flatten().collect();
    assert_eq!(rebuilt, data.items);
    assert_eq!(
        page_of.keys().collect::<HashSet<_>>().len(),
        data.items.len()
    );
    for (req_id, call_id) in &data.valid_pairs {
        assert_eq!(page_of.get(req_id), page_of.get(call_id), "pair {req_id}");
    }
    assert_ne!(
        page_of.get(&data.oversize_pair.0),
        page_of.get(&data.oversize_pair.1)
    );
    drop(handle);
    system.shutdown().await;
}
