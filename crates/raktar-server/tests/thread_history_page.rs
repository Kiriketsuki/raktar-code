use std::collections::HashSet;

use raktar_core::ThreadRecord;
use raktar_messages::{ActivityItemRecord, RunRecord, Value};
use raktar_server::thread_parts::{
    HistoryPage, PageToken, ThreadProjection, fill_first_page, fill_history_page,
};

const RUN_GAP: u64 = 1_u64 << 32;
const KIB: usize = 1024;
const STAMP: &str = "2027-01-01T00:00:00Z";

fn ordinal(run: u64, index: u64) -> u64 {
    run * RUN_GAP + index
}

fn thread_record() -> ThreadRecord {
    ThreadRecord {
        thread_id: "thread-1".to_string(),
        project_id: "project-1".to_string(),
        title: "Thread".to_string(),
        status: "idle".to_string(),
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        permission_mode: "unrestricted".to_string(),
        work_style: "normal_work".to_string(),
        retired: false,
        retired_at: None,
        created_at: STAMP.to_string(),
        updated_at: STAMP.to_string(),
        last_visited_at: None,
        deleted_at: None,
    }
}

fn item(
    item_id: &str,
    ordinal: u64,
    run_id: Option<&str>,
    item_type: &str,
    maker: &str,
    text_bytes: usize,
) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: "thread-1".to_string(),
        run_id: run_id.map(str::to_string),
        attempt_id: None,
        ordinal,
        item_type: item_type.to_string(),
        status: "completed".to_string(),
        body: Value::Record(vec![
            ("role".to_string(), Value::Text("assistant".to_string())),
            ("maker".to_string(), Value::Text(maker.to_string())),
            ("text".to_string(), Value::Text("x".repeat(text_bytes))),
            ("created_at".to_string(), Value::Text(STAMP.to_string())),
        ]),
        updated_at: STAMP.to_string(),
    }
}

fn run_record(ordinal_index: u64, start_id: &str) -> RunRecord {
    RunRecord {
        run_id: format!("run-{ordinal_index}"),
        thread_id: "thread-1".to_string(),
        ordinal: ordinal_index,
        user_message_id: start_id.to_string(),
        status: "completed".to_string(),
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

fn run_series(
    run_count: u64,
    items_per_run: u64,
    start_maker: impl Fn(u64) -> &'static str,
    extra_text_bytes: usize,
) -> (Vec<ActivityItemRecord>, Vec<RunRecord>) {
    let mut items = Vec::new();
    let mut runs = Vec::new();
    for run in 0..run_count {
        let run_id = format!("run-{run}");
        let start_id = format!("start-{run}");
        items.push(item(
            &start_id,
            ordinal(run, 0),
            Some(&run_id),
            "message",
            start_maker(run),
            0,
        ));
        for index in 1..items_per_run {
            let id = format!("item-{run}-{index}");
            items.push(item(
                &id,
                ordinal(run, index),
                Some(&run_id),
                "activity",
                "agent",
                extra_text_bytes,
            ));
        }
        runs.push(run_record(run, &start_id));
    }
    (items, runs)
}

fn first_page_token(items: &[ActivityItemRecord], runs: Vec<RunRecord>) -> PageToken {
    let projection = fill_first_page(ThreadProjection {
        thread: thread_record(),
        runs,
        attempts: Vec::new(),
        pending_requests: Vec::new(),
        items: items.to_vec(),
        has_older_items: false,
        older_page_token: None,
        position: 1,
        capability_report: None,
    })
    .expect("first page");
    assert!(projection.has_older_items);
    projection.older_page_token.expect("snapshot page token")
}

fn history(items: &[ActivityItemRecord], cursor: &PageToken) -> HistoryPage {
    fill_history_page(items.to_vec(), cursor).expect("history page")
}

fn cursor_ordinal(cursor: &PageToken) -> u64 {
    cursor.as_str().parse().expect("cursor ordinal")
}

fn old_pages(items: &[ActivityItemRecord], first: &PageToken) -> Vec<HistoryPage> {
    let mut pages = Vec::new();
    let mut cursor = Some(first.clone());
    while let Some(token) = cursor {
        let page = history(items, &token);
        cursor = page.next_cursor.clone();
        pages.push(page);
        assert!(pages.len() <= 32, "page loop must end");
    }
    pages
}

fn assert_oldest_first(page: &HistoryPage) {
    assert!(
        page.items
            .windows(2)
            .all(|pair| pair[0].ordinal < pair[1].ordinal)
    );
}

#[test]
fn a44_b197_b198_b199_older_pages_hold_40_person_runs_each() {
    let (items, runs) = run_series(200, 4, |_| "user", 10 * KIB);
    let token = first_page_token(&items, runs);
    let cursor = cursor_ordinal(&token);
    let pages = old_pages(&items, &token);
    let mut seen = HashSet::new();
    for (index, page) in pages.iter().enumerate() {
        let last = index + 1 == pages.len();
        assert_oldest_first(page);
        assert_eq!(page.has_older_items, !last);
        assert_eq!(page.next_cursor.is_some(), !last);
        let starts = page
            .items
            .iter()
            .filter(|item| item.item_id.starts_with("start-"))
            .count();
        if last {
            assert_eq!(starts, 30);
            assert_eq!(page.items.len(), 120);
        } else {
            assert_eq!(starts, 40);
            assert_eq!(page.items.len(), 160);
            assert!(
                page.items
                    .first()
                    .expect("first")
                    .item_id
                    .starts_with("start-")
            );
        }
        for item in &page.items {
            assert!(seen.insert(item.item_id.clone()), "item appears once");
        }
    }
    assert_eq!(seen.len(), 760);
    assert!(
        items
            .iter()
            .filter(|item| item.ordinal < cursor)
            .all(|item| seen.contains(&item.item_id))
    );
}

#[test]
fn a44_b198_older_page_holds_1_000_items_for_one_person_run() {
    let (items, runs) = run_series(1, 5_000, |_| "user", KIB);
    let token = first_page_token(&items, runs);
    let page = history(&items, &token);
    assert_eq!(page.items.len(), 1_000);
    assert!(page.has_older_items);
    assert_oldest_first(&page);
}

#[test]
fn a44_b198_older_page_holds_300_runs_for_agent_thread_runs() {
    let (items, runs) = run_series(901, 3, |run| if run == 0 { "user" } else { "agent" }, KIB);
    let token = first_page_token(&items, runs);
    let page = history(&items, &token);
    let messages = page
        .items
        .iter()
        .filter(|item| item.item_type == "message")
        .count();
    assert_eq!(messages, 300);
    assert_eq!(page.items.len(), 900);
    assert!(page.has_older_items);
    assert_oldest_first(&page);
}

#[test]
fn a44_b202_older_page_holds_150_items_without_a_person_message() {
    let items: Vec<ActivityItemRecord> = (0..2_000_u64)
        .map(|index| {
            item(
                &format!("item-{index}"),
                index,
                None,
                "message",
                "agent",
                KIB,
            )
        })
        .collect();
    let token = first_page_token(&items, Vec::new());
    let page = history(&items, &token);
    assert_eq!(page.items.len(), 150);
    assert!(page.has_older_items);
    assert_oldest_first(&page);
    assert_eq!(page.items.first().expect("first").ordinal, 1_775);
    assert_eq!(page.items.last().expect("last").ordinal, 1_924);
}

#[test]
fn a44_b200_b201_older_page_holds_two_items_of_900_kib() {
    const LARGE: usize = 900 * KIB;
    let mut items = vec![item(
        "start-0",
        ordinal(0, 0),
        Some("run-0"),
        "message",
        "user",
        0,
    )];
    for index in 1..=10_u64 {
        let id = format!("assistant-{index}");
        items.push(item(
            &id,
            ordinal(0, index),
            Some("run-0"),
            "message",
            "agent",
            LARGE,
        ));
    }
    let token = first_page_token(&items, vec![run_record(0, "start-0")]);
    let page = history(&items, &token);
    assert_eq!(page.items.len(), 2);
    assert!(page.has_older_items);
    assert_oldest_first(&page);
}

#[test]
fn a44_b200_b201_an_item_above_2_mib_is_alone_on_its_page() {
    let items = vec![
        item("small-0", 0, None, "message", "agent", 0),
        item("small-1", 1, None, "message", "agent", 0),
        item("big", 2, None, "message", "agent", 3 * 1024 * KIB),
        item("small-3", 3, None, "message", "agent", 0),
        item("small-4", 4, None, "message", "agent", 0),
    ];
    let token = first_page_token(&items, Vec::new());
    let page = history(&items, &token);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items.first().expect("first").item_id, "big");
    assert!(page.has_older_items);
}

#[test]
fn b197_b198_b203_older_page_uses_only_gapped_ordinal_order() {
    let mut items = Vec::new();
    let mut runs = Vec::new();
    for run in 0..50_u64 {
        let id = format!("start-{run}");
        let run_id = format!("run-{run}");
        items.push(item(
            &id,
            ordinal(run, 7),
            Some(&run_id),
            "message",
            "user",
            0,
        ));
        runs.push(run_record(run, &id));
    }
    let token = first_page_token(&items, runs);
    assert_eq!(cursor_ordinal(&token), ordinal(40, 7));
    let page = history(&items, &token);
    assert_eq!(page.items.len(), 40);
    assert!(!page.has_older_items);
    assert_eq!(page.next_cursor, None);
    assert_eq!(page.items.first().expect("first").ordinal, ordinal(0, 7));
    assert_eq!(page.items.last().expect("last").ordinal, ordinal(39, 7));
    assert_oldest_first(&page);
}
