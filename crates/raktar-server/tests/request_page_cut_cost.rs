//! Read-cost tests proving zero extra reads without requests and bounded key lookups with pairs.

mod common;

use common::WAIT_TIMEOUT;
use common::thread_support::{accepted_create, create_thread, setup_ready};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_MESSAGE,
    APPROVAL_REQUEST_RECORD_KIND, RUN_RECORD_KIND, THREAD_STATUS_COMPLETED, THREAD_STATUS_QUEUED,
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
const FIRST_PAGE_SNAPSHOT_ROWS: usize = 501;
const SMALL_BYTES: usize = 8;
const COST_BYTES: usize = 16;
const BYTE_BOUND_ITEM_BYTES: usize = 900 * 1024;
const HIDDEN_LEAD_RUNS: u64 = 40;
const HIDDEN_INTERLEAVED_PAIRS: u64 = 10;
const HIDDEN_ITEMS_PER_RUN: u64 = 20;
const VISIBLE_TAIL_RUNS: u64 = 40;
const VISIBLE_ITEMS_PER_RUN: u64 = 50;
const COMPLETED_ONLY_RUNS: u64 = 10;
const COMPLETED_ONLY_ITEMS: u64 = 60;
const BYTE_HIDDEN_RUNS: u64 = 25;
const BYTE_HIDDEN_ITEMS: u64 = 20;
const BYTE_BIG_ITEMS: u64 = 3;
const HIDDEN_BOUNDARY_QUERIES: usize = 3;
const HIDDEN_BOUNDARY_ROWS: usize = 2_100;
const HIDDEN_INTERLEAVED_QUERIES: usize = 3;
const HIDDEN_INTERLEAVED_ROWS: usize = 1_600;
const BYTE_BOUND_QUERIES: usize = 2;
const BYTE_BOUND_ROWS: usize = 530;
const PAIR_LOOKUP_BOUND: usize = 64;
const BOUND_RUN_ITEMS: u64 = 1_200;
const BOUND_OLDER_REQUESTS: u64 = 80;
const BOUND_PAIR_CALL_INDEX: u64 = 202;
const BOUND_FIRST_KEPT_INDEX: u64 = 203;
const MID_RUN_OLDER_RUN: u64 = 1;
const MID_RUN_CUT_RUN: u64 = 2;
const MID_RUN_NEWER_RUN: u64 = 3;
const MID_RUN_CURSOR_RUN: u64 = 4;
const MID_RUN_OLDER_APPROVALS: u64 = 64;
const MID_RUN_CUT_ITEMS: u64 = 900;
const MID_RUN_NEWER_ITEMS: u64 = 200;
const MID_RUN_COUNT: usize = 3;
const MID_RUN_FIRST_BATCH_ROWS: usize = 1_000;
const MID_RUN_SECOND_BATCH_ROWS: usize = 165;
const MID_RUN_EXPECTED_QUERIES: usize = 4;
const MID_RUN_EXPECTED_ROWS: usize =
    MID_RUN_COUNT + MID_RUN_FIRST_BATCH_ROWS + MID_RUN_SECOND_BATCH_ROWS;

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
    visible: &[ActivityItemRecord],
    cursor: &PageToken,
) -> HistoryPage {
    let oracle = fill_history_page(visible.to_vec(), cursor).expect("history oracle");
    let actual = read_history(store, tid, cursor).await;
    assert_eq!(actual, oracle);
    actual
}

struct SeedSet {
    items: Vec<ActivityItemRecord>,
    runs: Vec<RunRecord>,
    visible: Vec<ActivityItemRecord>,
}

impl SeedSet {
    fn new() -> Self {
        Self {
            items: Vec::new(),
            runs: Vec::new(),
            visible: Vec::new(),
        }
    }

    fn push_run(&mut self, tid: &str, run: u64, count: u64, maker: &str, status: &str) {
        let start = self.items.len();
        let run_id = format!("{tid}-run-{run}");
        let start_id = format!("{tid}-s-{run}");
        for index in 0..count {
            let (id, kind, item_maker) = if index == 0 {
                (start_id.clone(), ACTIVITY_ITEM_TYPE_MESSAGE, maker)
            } else {
                (format!("{tid}-r{run}-{index}"), ITEM_TYPE_ACTIVITY, "agent")
            };
            let entry = make_item(
                tid,
                id,
                ordinal(run, index),
                Some(&run_id),
                kind,
                item_maker,
                SMALL_BYTES,
            );
            self.items.push(entry);
        }
        self.runs.push(make_run(tid, run_id, run, start_id, status));
        if status == THREAD_STATUS_COMPLETED {
            self.visible.extend_from_slice(&self.items[start..]);
        }
    }

    fn push_item(&mut self, item: ActivityItemRecord) {
        self.visible.push(item.clone());
        self.items.push(item);
    }
}

fn build_hidden_runs_thread(tid: &str) -> SeedSet {
    let mut set = SeedSet::new();
    let (queued, done) = (THREAD_STATUS_QUEUED, THREAD_STATUS_COMPLETED);
    for run in 0..HIDDEN_LEAD_RUNS {
        set.push_run(tid, run, HIDDEN_ITEMS_PER_RUN, "user", queued);
    }
    for offset in 0..(HIDDEN_INTERLEAVED_PAIRS * 2) {
        let run = HIDDEN_LEAD_RUNS + offset;
        let (count, status) = if offset % 2 == 0 {
            (HIDDEN_ITEMS_PER_RUN, queued)
        } else {
            (VISIBLE_ITEMS_PER_RUN, done)
        };
        set.push_run(tid, run, count, "user", status);
    }
    let tail_start = HIDDEN_LEAD_RUNS + HIDDEN_INTERLEAVED_PAIRS * 2;
    for run in tail_start..(tail_start + VISIBLE_TAIL_RUNS) {
        set.push_run(tid, run, VISIBLE_ITEMS_PER_RUN, "user", done);
    }
    set
}

fn build_completed_only_thread(tid: &str) -> SeedSet {
    let mut set = SeedSet::new();
    for run in 0..COMPLETED_ONLY_RUNS {
        set.push_run(
            tid,
            run,
            COMPLETED_ONLY_ITEMS,
            "user",
            THREAD_STATUS_COMPLETED,
        );
    }
    set
}

fn build_byte_bound_thread(tid: &str) -> SeedSet {
    let mut set = SeedSet::new();
    for run in 0..BYTE_HIDDEN_RUNS {
        set.push_run(tid, run, BYTE_HIDDEN_ITEMS, "user", THREAD_STATUS_QUEUED);
    }
    let r = BYTE_HIDDEN_RUNS;
    let (run_id, start_id) = (format!("{tid}-run-{r}"), format!("{tid}-s-{r}"));
    let run_ref = Some(run_id.as_str());
    let start = make_item(
        tid,
        start_id.clone(),
        ordinal(r, 0),
        run_ref,
        ACTIVITY_ITEM_TYPE_MESSAGE,
        "user",
        COST_BYTES,
    );
    set.push_item(start);
    for idx in 1..=BYTE_BIG_ITEMS {
        let big = make_item(
            tid,
            format!("{tid}-big-{idx}"),
            ordinal(r, idx),
            run_ref,
            ITEM_TYPE_ACTIVITY,
            "agent",
            BYTE_BOUND_ITEM_BYTES,
        );
        set.push_item(big);
    }
    set.runs
        .push(make_run(tid, run_id, r, start_id, THREAD_STATUS_COMPLETED));
    set
}

async fn check_zero_extra_first_page(
    store: &StoreHandle,
    tid: &str,
    visible: &[ActivityItemRecord],
) -> ThreadProjection {
    store.reset_thread_row_read_count();
    let projection = read_projection(store, tid).await;
    assert_eq!(projection, first_oracle(&projection, visible));
    assert_eq!(
        store.snapshot_activity_row_read_count(),
        FIRST_PAGE_SNAPSHOT_ROWS
    );
    assert_eq!(store.thread_row_read_count(), 0);
    assert_eq!(store.thread_rows_query_count(), 0);
    assert_eq!(store.point_row_read_count(), 0);
    projection
}

async fn check_exact_read_cost(
    store: &StoreHandle,
    tid: &str,
    visible: &[ActivityItemRecord],
    cursor: &PageToken,
    expected: (usize, usize),
) {
    store.reset_thread_row_read_count();
    let _ = compare_history(store, tid, visible, cursor).await;
    assert_eq!(store.point_row_read_count(), 0);
    assert_eq!(store.thread_rows_query_count(), expected.0);
    assert_eq!(store.thread_row_read_count(), expected.1);
}

#[tokio::test]
async fn no_request_thread_reads_match_main_with_501_rows_and_many_hidden_runs() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-no-req").await;
    let store = system.store_handle();

    let hidden_tid = "hidden-thread";
    new_thread(&handle, hidden_tid).await;
    let hidden = build_hidden_runs_thread(hidden_tid);
    seed(&store, hidden_tid, &hidden.items, &hidden.runs).await;
    let first = check_zero_extra_first_page(&store, hidden_tid, &hidden.visible).await;
    let boundary = first.older_page_token.expect("older cursor");
    let hidden_cost = (HIDDEN_BOUNDARY_QUERIES, HIDDEN_BOUNDARY_ROWS);
    check_exact_read_cost(&store, hidden_tid, &hidden.visible, &boundary, hidden_cost).await;
    let top_ord = ordinal(HIDDEN_LEAD_RUNS + HIDDEN_INTERLEAVED_PAIRS * 2, 0);
    let top = PageToken::from_ordinal(top_ord);
    let top_cost = (HIDDEN_INTERLEAVED_QUERIES, HIDDEN_INTERLEAVED_ROWS);
    check_exact_read_cost(&store, hidden_tid, &hidden.visible, &top, top_cost).await;

    let completed_tid = "completed-thread";
    new_thread(&handle, completed_tid).await;
    let completed = build_completed_only_thread(completed_tid);
    seed(&store, completed_tid, &completed.items, &completed.runs).await;
    let _ = check_zero_extra_first_page(&store, completed_tid, &completed.visible).await;

    let byte_tid = "byte-thread";
    new_thread(&handle, byte_tid).await;
    let byte = build_byte_bound_thread(byte_tid);
    seed(&store, byte_tid, &byte.items, &byte.runs).await;
    let byte_cursor = PageToken::from_ordinal(ordinal(BYTE_HIDDEN_RUNS, BYTE_BIG_ITEMS + 1));
    let byte_cost = (BYTE_BOUND_QUERIES, BYTE_BOUND_ROWS);
    check_exact_read_cost(&store, byte_tid, &byte.visible, &byte_cursor, byte_cost).await;

    drop(handle);
    system.shutdown().await;
}

fn build_mid_run_cut_thread(tid: &str) -> (Vec<ActivityItemRecord>, Vec<RunRecord>) {
    let mut set = SeedSet::new();
    let older_run_id = format!("{tid}-run-{MID_RUN_OLDER_RUN}");
    let older_start_id = format!("{tid}-s-{MID_RUN_OLDER_RUN}");
    set.push_item(make_item(
        tid,
        older_start_id.clone(),
        ordinal(MID_RUN_OLDER_RUN, 0),
        Some(&older_run_id),
        ACTIVITY_ITEM_TYPE_MESSAGE,
        "user",
        COST_BYTES,
    ));
    for idx in 1..=MID_RUN_OLDER_APPROVALS {
        let req_id = format!("{tid}-older-req-{idx}");
        set.push_item(make_req(
            tid,
            &req_id,
            ordinal(MID_RUN_OLDER_RUN, idx),
            Some(&older_run_id),
            None,
            COST_BYTES,
        ));
    }
    set.runs.push(make_run(
        tid,
        older_run_id,
        MID_RUN_OLDER_RUN,
        older_start_id,
        THREAD_STATUS_COMPLETED,
    ));
    set.push_run(
        tid,
        MID_RUN_CUT_RUN,
        MID_RUN_CUT_ITEMS,
        "user",
        THREAD_STATUS_COMPLETED,
    );
    set.push_run(
        tid,
        MID_RUN_NEWER_RUN,
        MID_RUN_NEWER_ITEMS,
        "user",
        THREAD_STATUS_COMPLETED,
    );
    (set.items, set.runs)
}

#[tokio::test]
async fn mid_run_cut_without_requests_never_reads_older_run_approvals() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-mid-run").await;
    let tid = "mid-run-thread";
    new_thread(&handle, tid).await;
    let (items, runs) = build_mid_run_cut_thread(tid);
    let store = system.store_handle();
    seed(&store, tid, &items, &runs).await;
    let cursor = PageToken::from_ordinal(ordinal(MID_RUN_CURSOR_RUN, 0));
    let expected = (MID_RUN_EXPECTED_QUERIES, MID_RUN_EXPECTED_ROWS);
    check_exact_read_cost(&store, tid, &items, &cursor, expected).await;
    drop(handle);
    system.shutdown().await;
}

fn bound_item_at(
    tid: &str,
    run_id: &str,
    start_id: &str,
    call_id: &str,
    idx: u64,
) -> ActivityItemRecord {
    let ord = ordinal(0, idx);
    let run_ref = Some(run_id);
    if idx == 0 {
        return make_item(
            tid,
            start_id.to_string(),
            ord,
            run_ref,
            ACTIVITY_ITEM_TYPE_MESSAGE,
            "user",
            COST_BYTES,
        );
    }
    if idx <= BOUND_OLDER_REQUESTS {
        let req_id = format!("{tid}-req-{idx}");
        let target = (idx == BOUND_OLDER_REQUESTS).then_some(call_id);
        return make_req(tid, &req_id, ord, run_ref, target, COST_BYTES);
    }
    let (id, kind) = if idx == BOUND_PAIR_CALL_INDEX {
        (call_id.to_string(), ITEM_TYPE_COMMAND)
    } else {
        (format!("{tid}-i-{idx}"), ITEM_TYPE_ACTIVITY)
    };
    make_item(tid, id, ord, run_ref, kind, "agent", COST_BYTES)
}

fn build_lookup_bound_thread(tid: &str) -> (Vec<ActivityItemRecord>, Vec<RunRecord>, String) {
    let (run_id, start_id) = (format!("{tid}-run-0"), format!("{tid}-s-0"));
    let call_id = format!("{tid}-call-newest");
    let cap = usize::try_from(BOUND_RUN_ITEMS).expect("cap fits");
    let mut items = Vec::with_capacity(cap);
    for idx in 0..BOUND_RUN_ITEMS {
        items.push(bound_item_at(tid, &run_id, &start_id, &call_id, idx));
    }
    let run = make_run(tid, run_id, 0, start_id, THREAD_STATUS_COMPLETED);
    (items, vec![run], call_id)
}

#[tokio::test]
async fn cut_run_primary_key_lookups_stay_bounded_above_limit() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-bound").await;
    let tid = "bound-thread";
    new_thread(&handle, tid).await;
    let (items, runs, call_id) = build_lookup_bound_thread(tid);
    let store = system.store_handle();
    seed(&store, tid, &items, &runs).await;
    store.reset_thread_row_read_count();
    let cursor = PageToken::from_ordinal(ordinal(0, BOUND_RUN_ITEMS));
    let page = read_history(&store, tid, &cursor).await;
    let point_reads = store.point_row_read_count();
    assert_eq!(point_reads, PAIR_LOOKUP_BOUND);
    assert!(page.has_older_items);
    assert_eq!(
        page.items.first().map(|item| item.ordinal),
        Some(ordinal(0, BOUND_FIRST_KEPT_INDEX))
    );
    assert_eq!(
        page.next_cursor,
        Some(PageToken::from_ordinal(ordinal(0, BOUND_FIRST_KEPT_INDEX)))
    );
    assert!(!page.items.iter().any(|item| item.item_id == call_id));
    drop(handle);
    system.shutdown().await;
}
