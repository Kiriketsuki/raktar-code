use raktar_core::ThreadRecord;
use raktar_messages::{ActivityItemRecord, RunRecord, Value};
use raktar_server::thread_parts::{PageToken, ThreadPartsError, ThreadProjection, fill_first_page};

const LARGE_TEXT_BYTES: usize = 150 * 1024;
const HUGE_TEXT_BYTES: usize = 600 * 1024;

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
        created_at: "2027-01-01T00:00:00Z".to_string(),
        updated_at: "2027-01-01T00:00:00Z".to_string(),
        deleted_at: None,
    }
}

fn body(maker: &str, text_bytes: usize) -> Value {
    Value::Record(vec![
        ("role".to_string(), Value::Text("assistant".to_string())),
        ("maker".to_string(), Value::Text(maker.to_string())),
        ("text".to_string(), Value::Text("x".repeat(text_bytes))),
        (
            "created_at".to_string(),
            Value::Text("2027-01-01T00:00:00Z".to_string()),
        ),
    ])
}

fn item(item_id: &str, ordinal: u64, maker: &str, text_bytes: usize) -> ActivityItemRecord {
    ActivityItemRecord {
        item_id: item_id.to_string(),
        thread_id: "thread-1".to_string(),
        run_id: None,
        ordinal,
        item_type: "message".to_string(),
        status: "completed".to_string(),
        body: body(maker, text_bytes),
        updated_at: "2027-01-01T00:00:00Z".to_string(),
    }
}

fn run_record(index: usize, start_id: &str) -> RunRecord {
    let ordinal = u64::try_from(index).expect("run ordinal fits");
    RunRecord {
        run_id: format!("run-{index}"),
        thread_id: "thread-1".to_string(),
        ordinal,
        user_message_id: start_id.to_string(),
        status: "completed".to_string(),
        current_attempt: None,
        provider: "local-acp".to_string(),
        model: "default".to_string(),
        requested_at: "2027-01-01T00:00:00Z".to_string(),
        started_at: None,
        completed_at: None,
        on_hold: false,
        stop_requested_at: None,
        queued_message: None,
    }
}

fn series(
    run_count: usize,
    items_per_run: usize,
    start_maker: impl Fn(usize) -> &'static str,
) -> (Vec<ActivityItemRecord>, Vec<RunRecord>) {
    let mut items = Vec::with_capacity(run_count * items_per_run);
    let mut runs = Vec::with_capacity(run_count);
    let mut ordinal = 0_u64;
    for run_index in 0..run_count {
        let start_id = format!("run-start-{run_index}");
        items.push(item(&start_id, ordinal, start_maker(run_index), 0));
        ordinal += 1;
        for other_index in 1..items_per_run {
            let id = format!("run-item-{run_index}-{other_index}");
            items.push(item(&id, ordinal, "agent", 0));
            ordinal += 1;
        }
        runs.push(run_record(run_index, &start_id));
    }
    (items, runs)
}

fn first_page(
    items: Vec<ActivityItemRecord>,
    runs: Vec<RunRecord>,
) -> Result<ThreadProjection, ThreadPartsError> {
    fill_first_page(ThreadProjection {
        thread: thread_record(),
        runs,
        attempts: Vec::new(),
        pending_requests: Vec::new(),
        items,
        has_older_items: false,
        older_page_token: None,
        position: 1,
    })
}

fn token_text(projection: &ThreadProjection) -> Option<&str> {
    projection.older_page_token.as_ref().map(PageToken::as_str)
}

#[test]
fn b191_b204_b205_a45_first_page_holds_newest_40_items_for_200_person_runs() {
    let (items, runs) = series(200, 4, |_| "user");
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 40);
    assert_eq!(projection.items.first().expect("first").ordinal, 760);
    assert_eq!(projection.items.last().expect("last").ordinal, 799);
    assert_eq!(token_text(&projection), Some("760"));
}

#[test]
fn b204_b205_a45_first_page_holds_newest_500_items_for_20_person_runs() {
    let (items, runs) = series(20, 100, |_| "user");
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 500);
    assert_eq!(projection.items.first().expect("first").ordinal, 1_500);
    assert_eq!(projection.items.last().expect("last").ordinal, 1_999);
    assert_eq!(token_text(&projection), Some("1500"));
}

#[test]
fn b205_b208_a45_first_page_holds_all_500_items_of_one_person_run() {
    let (items, runs) = series(1, 500, |_| "user");
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 500);
    assert!(!projection.has_older_items);
    assert_eq!(token_text(&projection), None);
}

#[test]
fn b205_b206_b208_a45_first_page_holds_newest_75_items_of_501_item_person_run() {
    let (items, runs) = series(1, 501, |_| "user");
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 75);
    assert_eq!(projection.items.first().expect("first").ordinal, 426);
    assert_eq!(projection.items.last().expect("last").ordinal, 500);
    assert_eq!(token_text(&projection), Some("426"));
}

#[test]
fn b206_a45_first_page_holds_newest_75_items_with_no_person_message() {
    let items: Vec<ActivityItemRecord> = (0..2_000_u64)
        .map(|ordinal| item(&format!("item-{ordinal}"), ordinal, "agent", 0))
        .collect();
    let projection = first_page(items, Vec::new()).expect("first page");
    assert_eq!(projection.items.len(), 75);
    assert_eq!(
        projection.items.first().expect("first").item_id.as_str(),
        "item-1925"
    );
    assert_eq!(
        projection.items.last().expect("last").item_id.as_str(),
        "item-1999"
    );
    assert_eq!(token_text(&projection), Some("1925"));
}

#[test]
fn b205_b206_a45_person_message_requires_maker_equal_user() {
    let (items, runs) = series(11, 4, |_| "user");
    let person = first_page(items, runs).expect("person first page");
    assert_eq!(person.items.len(), 40);
    assert_eq!(token_text(&person), Some("4"));
    for maker in ["agent", "system", "User", "human"] {
        let (items, runs) = series(11, 4, |_| maker);
        let other = first_page(items, runs).expect("other first page");
        assert_eq!(other.items.len(), 44, "maker {maker}");
        assert!(!other.has_older_items, "maker {maker}");
        assert_eq!(token_text(&other), None, "maker {maker}");
    }
}

#[test]
fn b205_b208_a45_first_page_holds_newest_150_runs() {
    let (items, runs) = series(300, 2, |index| if index == 200 { "user" } else { "agent" });
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 300);
    assert_eq!(
        projection.items.first().expect("first").item_id.as_str(),
        "run-start-150"
    );
    assert_eq!(token_text(&projection), Some("300"));
}

#[test]
fn b191_b206_b207_a45_first_page_holds_newest_three_large_items() {
    let mut items = vec![item("start", 0, "user", 0)];
    for index in 0..10_u64 {
        let ordinal = index + 1;
        let id = format!("assistant-{index}");
        items.push(item(&id, ordinal, "agent", LARGE_TEXT_BYTES));
    }
    let runs = vec![run_record(0, "start")];
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 3);
    assert_eq!(
        projection.items.first().expect("first").item_id.as_str(),
        "assistant-7"
    );
    assert_eq!(
        projection.items.last().expect("last").item_id.as_str(),
        "assistant-9"
    );
    assert_eq!(token_text(&projection), Some("8"));
}

#[test]
fn b191_b205_first_page_uses_the_order_of_gapped_ordinals() {
    const RUN_GAP: u64 = 1_u64 << 32;
    const FIRST_ITEM: u64 = 7;
    let mut items = Vec::new();
    let mut runs = Vec::new();
    for index in 0..12_u64 {
        let id = format!("start-{index}");
        let ordinal = index * RUN_GAP + FIRST_ITEM;
        items.push(item(&id, ordinal, "user", 0));
        runs.push(run_record(usize::try_from(index).expect("index fits"), &id));
    }
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 10);
    let oldest = 2 * RUN_GAP + FIRST_ITEM;
    let newest = 11 * RUN_GAP + FIRST_ITEM;
    assert_eq!(projection.items.first().expect("first").ordinal, oldest);
    assert_eq!(projection.items.last().expect("last").ordinal, newest);
    let token = oldest.to_string();
    assert_eq!(token_text(&projection), Some(token.as_str()));
}

#[test]
fn b191_b207_first_page_always_holds_the_newest_item_above_512_kib() {
    let items = vec![
        item("old", 0, "agent", 0),
        item("big", 1, "agent", HUGE_TEXT_BYTES),
    ];
    let projection = first_page(items, Vec::new()).expect("first page");
    assert_eq!(projection.items.len(), 1);
    assert_eq!(
        projection.items.first().expect("first").item_id.as_str(),
        "big"
    );
    assert_eq!(token_text(&projection), Some("1"));
}

#[test]
fn b205_b206_first_page_does_not_count_a_message_without_maker_as_person() {
    let mut items = Vec::new();
    let mut runs = Vec::new();
    for index in 0..12_u64 {
        let id = format!("start-{index}");
        let mut entry = item(&id, index, "agent", 0);
        entry.body = Value::Record(vec![
            ("role".to_string(), Value::Text("assistant".to_string())),
            ("text".to_string(), Value::Text("Hi".to_string())),
            (
                "created_at".to_string(),
                Value::Text("2027-01-01T00:00:00Z".to_string()),
            ),
        ]);
        items.push(entry);
        runs.push(run_record(usize::try_from(index).expect("index fits"), &id));
    }
    let projection = first_page(items, runs).expect("first page");
    assert_eq!(projection.items.len(), 12);
}

#[test]
fn a45_first_page_fills_cloned_data_two_times_with_the_same_items() {
    let (items, runs) = series(20, 4, |_| "user");
    let first = first_page(items.clone(), runs.clone()).expect("first page");
    let second = first_page(items, runs).expect("second read");
    assert_eq!(first.items, second.items);
    assert_eq!(first.has_older_items, second.has_older_items);
    assert_eq!(token_text(&first), token_text(&second));
}
