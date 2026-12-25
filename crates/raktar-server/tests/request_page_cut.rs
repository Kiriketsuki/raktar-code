mod common;

use common::WAIT_TIMEOUT;
use common::thread_support::{accepted_create, create_thread, setup_ready};
use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, ACTIVITY_ITEM_TYPE_MESSAGE,
    RUN_RECORD_KIND, THREAD_STATUS_COMPLETED, THREAD_STATUS_QUEUED, thread_stream,
};
use raktar_messages::{ActivityItemRecord, RunRecord, Value, to_text};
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
const FIELD_TOOL_ITEM_ID: &str = "tool_item_id";
const HISTORY_PAGE_ITEM_LIMIT: usize = 1_000;
const SMALL_BYTES: usize = 8;
const OVERSIZE_BYTES: usize = 1_500_000;
const FIRST_RUNS: usize = 10;
const FIRST_RUN_ITEMS: usize = 60;
const FIRST_REQ_ORD: u64 = 95;
const FIRST_CALL_ORD: u64 = 105;
const FIRST_TRIM_START: u64 = 106;
const FIRST_TRIM_LEN: usize = 494;
const LONG_ITEMS: u64 = 1_200;
const BOUND_FIRST_ITEMS: u64 = 45;
const BOUND_OTHER_ITEMS: u64 = 25;
const BOUND_LAST_RUN: u64 = 42;
const HIDDEN_ROWS: u64 = 10;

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
    id: String,
    ord: u64,
    run: Option<&str>,
    target: Option<&str>,
    bytes: usize,
) -> ActivityItemRecord {
    let mut fields = base_body("agent", bytes);
    if let Some(target_id) = target {
        fields.push((
            FIELD_TOOL_ITEM_ID.to_string(),
            Value::Text(target_id.to_string()),
        ));
    }
    let mut entry = make_item(
        tid,
        id,
        ord,
        run,
        ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
        "agent",
        0,
    );
    entry.body = Value::Record(fields);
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

fn set_req(items: &mut [ActivityItemRecord], ord: u64, id: &str, target: Option<&str>) {
    let slot = items.iter_mut().find(|e| e.ordinal == ord).expect("slot");
    let mut fields = base_body("agent", SMALL_BYTES);
    if let Some(target_id) = target {
        fields.push((
            FIELD_TOOL_ITEM_ID.to_string(),
            Value::Text(target_id.to_string()),
        ));
    }
    slot.item_id = id.to_string();
    slot.item_type = ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST.to_string();
    slot.body = Value::Record(fields);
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
    let mut out = Vec::with_capacity(items.len() + runs.len());
    for entry in items {
        let text = to_text(entry).expect("item text");
        out.push(put(
            tid,
            ACTIVITY_ITEM_RECORD_KIND,
            &entry.item_id,
            text,
            entry.ordinal,
        ));
    }
    for run in runs {
        let text = to_text(run).expect("run text");
        out.push(put(tid, RUN_RECORD_KIND, &run.run_id, text, run.ordinal));
    }
    out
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

fn has_id(page: &HistoryPage, item_id: &str) -> bool {
    page.items.iter().any(|entry| entry.item_id == item_id)
}

fn push_run(
    tid: &str,
    items: &mut Vec<ActivityItemRecord>,
    runs: &mut Vec<RunRecord>,
    run: u64,
    count: u64,
    start_maker: &str,
    bytes: usize,
) {
    let run_id = format!("{tid}-run-{run}");
    let start_id = format!("{tid}-s-{run}");
    for index in 0..count {
        let (id, kind, maker) = if index == 0 {
            (start_id.clone(), ACTIVITY_ITEM_TYPE_MESSAGE, start_maker)
        } else {
            (format!("{tid}-r{run}-{index}"), ITEM_TYPE_ACTIVITY, "agent")
        };
        let ord = ordinal(run, index);
        items.push(make_item(tid, id, ord, Some(&run_id), kind, maker, bytes));
    }
    runs.push(make_run(
        tid,
        run_id,
        run,
        start_id,
        THREAD_STATUS_COMPLETED,
    ));
}

fn first_page_series(tid: &str) -> (Vec<ActivityItemRecord>, Vec<RunRecord>) {
    let mut items = Vec::with_capacity(FIRST_RUNS * FIRST_RUN_ITEMS);
    let mut runs = Vec::with_capacity(FIRST_RUNS);
    let mut ord = 0_u64;
    for r in 0..FIRST_RUNS {
        let run_id = format!("{tid}-run-{r}");
        let start_id = format!("{tid}-start-{r}");
        for i in 0..FIRST_RUN_ITEMS {
            let (id, kind, maker) = if i == 0 {
                (start_id.clone(), ACTIVITY_ITEM_TYPE_MESSAGE, "user")
            } else {
                (format!("{tid}-item-{r}-{i}"), ITEM_TYPE_ACTIVITY, "agent")
            };
            items.push(make_item(
                tid,
                id,
                ord,
                Some(&run_id),
                kind,
                maker,
                SMALL_BYTES,
            ));
            ord += 1;
        }
        let run_ord = u64::try_from(r + 1).expect("run ordinal fits");
        runs.push(make_run(
            tid,
            run_id,
            run_ord,
            start_id,
            THREAD_STATUS_COMPLETED,
        ));
    }
    (items, runs)
}

async fn check_first_page_case(
    store: &StoreHandle,
    handle: &CommandHandle,
    tid: &str,
    request_first: bool,
) {
    new_thread(handle, tid).await;
    let (mut items, runs) = first_page_series(tid);
    let req_id = format!("{tid}-req");
    let call_id = format!("{tid}-call");
    let (req_ord, call_ord) = if request_first {
        (FIRST_REQ_ORD, FIRST_CALL_ORD)
    } else {
        (FIRST_CALL_ORD, FIRST_REQ_ORD)
    };
    set_req(&mut items, req_ord, &req_id, Some(&call_id));
    set_cmd(&mut items, call_ord, &call_id);
    seed(store, tid, &items, &runs).await;
    let projection = read_projection(store, tid).await;
    assert_eq!(projection, first_oracle(&projection, &items));
    assert!(projection.has_older_items);
    assert_eq!(projection.items.len(), FIRST_TRIM_LEN);
    assert_eq!(
        projection.items.first().expect("first").ordinal,
        FIRST_TRIM_START
    );
    let token = PageToken::from_ordinal(FIRST_TRIM_START);
    assert_eq!(projection.older_page_token.as_ref(), Some(&token));
    let page_two = compare_history(store, tid, &items, &token).await;
    assert!(has_id(&page_two, &req_id) && has_id(&page_two, &call_id));
}

#[tokio::test]
async fn first_page_projection_keeps_request_and_call_together_when_cut_in_both_orders() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-first").await;
    let store = system.store_handle();
    check_first_page_case(&store, &handle, "first-req-before-call", true).await;
    check_first_page_case(&store, &handle, "first-call-before-req", false).await;
    drop(handle);
    system.shutdown().await;
}

fn single_run(tid: &str, count: u64) -> (Vec<ActivityItemRecord>, Vec<RunRecord>) {
    let run_id = format!("{tid}-run-0");
    let start_id = format!("{tid}-start-0");
    let mut items = Vec::with_capacity(usize::try_from(count).expect("count fits"));
    for i in 0..count {
        let (id, kind, maker) = if i == 0 {
            (start_id.clone(), ACTIVITY_ITEM_TYPE_MESSAGE, "user")
        } else {
            (format!("{tid}-i-{i}"), ITEM_TYPE_ACTIVITY, "agent")
        };
        items.push(make_item(
            tid,
            id,
            i,
            Some(&run_id),
            kind,
            maker,
            SMALL_BYTES,
        ));
    }
    (
        items,
        vec![make_run(tid, run_id, 1, start_id, THREAD_STATUS_COMPLETED)],
    )
}

async fn check_single_cut(store: &StoreHandle, handle: &CommandHandle, tid: &str, req_first: bool) {
    new_thread(handle, tid).await;
    let (mut items, runs) = single_run(tid, LONG_ITEMS);
    let req_id = format!("{tid}-req");
    let call_id = format!("{tid}-call");
    let (req_ord, call_ord) = if req_first { (195, 205) } else { (205, 195) };
    set_req(&mut items, req_ord, &req_id, Some(&call_id));
    set_cmd(&mut items, call_ord, &call_id);
    seed(store, tid, &items, &runs).await;
    let p1 = compare_history(store, tid, &items, &PageToken::from_ordinal(LONG_ITEMS)).await;
    assert_eq!(p1.items.first().expect("first").ordinal, 206);
    let p2 = compare_history(store, tid, &items, p1.next_cursor.as_ref().expect("cursor")).await;
    assert!(has_id(&p2, &req_id) && has_id(&p2, &call_id));
}

async fn check_person_run_bound(store: &StoreHandle, handle: &CommandHandle) {
    let tid = "h-run-bound";
    new_thread(handle, tid).await;
    let (mut items, mut runs) = (Vec::new(), Vec::new());
    push_run(tid, &mut items, &mut runs, 1, 1, "agent", 0);
    let (req_id, call_id) = (format!("{tid}-req"), format!("{tid}-call"));
    for i in 0..5_u64 {
        let ord = ordinal(2, i);
        let entry = if i == 2 {
            make_req(tid, req_id.clone(), ord, None, Some(&call_id), SMALL_BYTES)
        } else {
            let id = format!("{tid}-no-{i}");
            make_item(tid, id, ord, None, ACTIVITY_ITEM_TYPE_MESSAGE, "agent", 0)
        };
        items.push(entry);
    }
    push_run(tid, &mut items, &mut runs, 3, 4, "user", SMALL_BYTES);
    set_cmd(&mut items, ordinal(3, 2), &call_id);
    for run in 4..=BOUND_LAST_RUN {
        let count = if run == 4 {
            BOUND_FIRST_ITEMS
        } else {
            BOUND_OTHER_ITEMS
        };
        push_run(tid, &mut items, &mut runs, run, count, "user", SMALL_BYTES);
    }
    seed(store, tid, &items, &runs).await;
    let cursor = PageToken::from_ordinal(ordinal(BOUND_LAST_RUN + 1, 0));
    let p1 = compare_history(store, tid, &items, &cursor).await;
    assert_eq!(p1.items.first().expect("first").ordinal, ordinal(3, 3));
    let p2 = compare_history(store, tid, &items, p1.next_cursor.as_ref().expect("cursor")).await;
    assert!(has_id(&p2, &req_id) && has_id(&p2, &call_id));
}

async fn check_crossing(store: &StoreHandle, handle: &CommandHandle) {
    let tid = "h-crossing";
    new_thread(handle, tid).await;
    let (mut items, runs) = single_run(tid, LONG_ITEMS);
    let ids = ["r1", "r2", "c1", "c3", "c2", "r3"].map(|name| format!("{tid}-{name}"));
    set_req(&mut items, 198, &ids[0], Some(&ids[2]));
    set_req(&mut items, 202, &ids[1], Some(&ids[4]));
    set_cmd(&mut items, 204, &ids[2]);
    set_cmd(&mut items, 207, &ids[3]);
    set_cmd(&mut items, 209, &ids[4]);
    set_req(&mut items, 214, &ids[5], Some(&ids[3]));
    seed(store, tid, &items, &runs).await;
    let p1 = compare_history(store, tid, &items, &PageToken::from_ordinal(LONG_ITEMS)).await;
    assert_eq!(p1.items.first().expect("first").ordinal, 215);
    let p2 = compare_history(store, tid, &items, p1.next_cursor.as_ref().expect("cursor")).await;
    assert!(ids.iter().all(|id| has_id(&p2, id)));
}

async fn check_oversize(store: &StoreHandle, handle: &CommandHandle) {
    let tid = "h-oversize";
    new_thread(handle, tid).await;
    let (r0, start_id) = (format!("{tid}-run-0"), format!("{tid}-start"));
    let (req_id, call_id) = (format!("{tid}-big-req"), format!("{tid}-big-call"));
    let items = vec![
        make_item(
            tid,
            start_id.clone(),
            0,
            Some(&r0),
            ACTIVITY_ITEM_TYPE_MESSAGE,
            "user",
            0,
        ),
        make_req(
            tid,
            req_id.clone(),
            1,
            Some(&r0),
            Some(&call_id),
            OVERSIZE_BYTES,
        ),
        make_item(
            tid,
            call_id.clone(),
            2,
            Some(&r0),
            ITEM_TYPE_COMMAND,
            "agent",
            OVERSIZE_BYTES,
        ),
    ];
    let runs = vec![make_run(tid, r0, 1, start_id, THREAD_STATUS_COMPLETED)];
    seed(store, tid, &items, &runs).await;
    let p1 = compare_history(store, tid, &items, &PageToken::from_ordinal(3)).await;
    assert_eq!(p1.items.len(), 1);
    assert!(has_id(&p1, &call_id));
    let p2 = compare_history(store, tid, &items, p1.next_cursor.as_ref().expect("cursor")).await;
    assert!(has_id(&p2, &req_id) && !has_id(&p2, &call_id));
}

async fn check_unmatched(store: &StoreHandle, handle: &CommandHandle) {
    let tid = "h-unmatched";
    new_thread(handle, tid).await;
    let (mut items, runs) = single_run(tid, LONG_ITEMS);
    set_req(&mut items, 195, &format!("{tid}-m1"), None);
    set_req(&mut items, 196, &format!("{tid}-m2"), Some("  \t "));
    set_req(&mut items, 197, &format!("{tid}-m3"), Some("missing-old"));
    set_req(&mut items, 202, &format!("{tid}-m4"), Some("missing-page"));
    set_req(&mut items, 203, &format!("{tid}-m5"), Some(""));
    seed(store, tid, &items, &runs).await;
    let page = compare_history(store, tid, &items, &PageToken::from_ordinal(LONG_ITEMS)).await;
    assert_eq!(page.items.len(), HISTORY_PAGE_ITEM_LIMIT);
    assert_eq!(page.items.first().expect("first").ordinal, 200);
}

fn build_hidden_case(
    tid: &str,
    req_id: &str,
    call_id: &str,
) -> (
    Vec<ActivityItemRecord>,
    Vec<ActivityItemRecord>,
    Vec<RunRecord>,
    String,
) {
    let (r0, rq) = (format!("{tid}-run-0"), format!("{tid}-run-queued"));
    let mut visible = Vec::new();
    for i in 0..LONG_ITEMS {
        let ord = ordinal(if i < 200 { 0 } else { 2 }, i);
        let (id, kind, maker) = if i == 0 {
            (format!("{tid}-s0"), ACTIVITY_ITEM_TYPE_MESSAGE, "user")
        } else {
            (format!("{tid}-v-{i}"), ITEM_TYPE_ACTIVITY, "agent")
        };
        visible.push(make_item(tid, id, ord, Some(&r0), kind, maker, SMALL_BYTES));
    }
    set_req(&mut visible, ordinal(0, 195), req_id, Some(call_id));
    set_cmd(&mut visible, ordinal(2, 205), call_id);
    let mut seeded = visible.clone();
    for i in 0..HIDDEN_ROWS {
        let id = format!("{tid}-q-{i}");
        seeded.push(make_item(
            tid,
            id,
            ordinal(1, i),
            Some(&rq),
            ITEM_TYPE_ACTIVITY,
            "agent",
            SMALL_BYTES,
        ));
    }
    let runs = vec![
        make_run(tid, r0, 1, format!("{tid}-s0"), THREAD_STATUS_COMPLETED),
        make_run(
            tid,
            rq.clone(),
            2,
            format!("{tid}-q-0"),
            THREAD_STATUS_QUEUED,
        ),
    ];
    (visible, seeded, runs, rq)
}

async fn check_hidden(store: &StoreHandle, handle: &CommandHandle) {
    let tid = "h-hidden";
    new_thread(handle, tid).await;
    let (req_id, call_id) = (format!("{tid}-req"), format!("{tid}-call"));
    let (visible, seeded, runs, rq) = build_hidden_case(tid, &req_id, &call_id);
    seed(store, tid, &seeded, &runs).await;
    let cursor = PageToken::from_ordinal(ordinal(2, LONG_ITEMS));
    let p1 = compare_history(store, tid, &visible, &cursor).await;
    assert_eq!(p1.items.first().expect("first").ordinal, ordinal(2, 206));
    let p2 = compare_history(
        store,
        tid,
        &visible,
        p1.next_cursor.as_ref().expect("cursor"),
    )
    .await;
    assert!(has_id(&p2, &req_id) && has_id(&p2, &call_id));
    let any_hidden = p1
        .items
        .iter()
        .chain(&p2.items)
        .any(|e| e.run_id.as_deref() == Some(rq.as_str()));
    assert!(!any_hidden);
}

#[tokio::test]
async fn history_page_matches_oracle_for_cut_pairs_crossing_and_oversize() {
    let (_home, mut system, handle, _) = setup_ready("request-page-cut-history").await;
    let store = system.store_handle();
    check_single_cut(&store, &handle, "h-item-bound", true).await;
    check_single_cut(&store, &handle, "h-call-first", false).await;
    check_person_run_bound(&store, &handle).await;
    check_crossing(&store, &handle).await;
    check_oversize(&store, &handle).await;
    check_unmatched(&store, &handle).await;
    check_hidden(&store, &handle).await;
    drop(handle);
    system.shutdown().await;
}
