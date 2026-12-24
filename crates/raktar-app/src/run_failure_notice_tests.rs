use serde_json::{Value, json};

use super::*;

fn projection(runs: Value, items: Value) -> Value {
    json!({"runs": runs, "items": items})
}

fn failed_presented() -> Option<PresentedRunRef<'static>> {
    Some(PresentedRunRef {
        run_id: "r1",
        status: "failed",
    })
}

fn error_item(run_id: &str, tag: &str, message: &str) -> Value {
    json!({
        "item_id": format!("{run_id}-error"),
        "run_id": run_id,
        "type": "error",
        "status": "failed",
        "body": {"tag": tag, "message": message, "created_at": "t"}
    })
}

#[test]
fn b47_a15_failed_run_shows_reason_from_tag_and_message_of_error_item() {
    let mut model = RunFailureNoticeModel::new();
    let items = json!([
        error_item("r0", "old-error", "old message"),
        error_item("r1", "transport-closed", "model refused")
    ]);
    let data = projection(
        json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]),
        items,
    );
    let notice = model
        .notice("t1", 1, failed_presented(), Some(&data))
        .expect("notice");
    assert_eq!(notice.id, texts::NOTICE_ID);
    assert_eq!(notice.thread_id, "t1");
    assert_eq!(notice.run_id, "r1");
    assert_eq!(
        notice.text,
        "The run failed: Connection closed: model refused"
    );
}

#[test]
fn b47_no_error_item_shows_plain_text_then_reason_arrives() {
    let mut model = RunFailureNoticeModel::new();
    let runs = json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]);
    let empty = projection(runs.clone(), json!([]));
    let notice = model
        .notice("t1", 1, failed_presented(), Some(&empty))
        .expect("notice");
    assert_eq!(notice.text, texts::NO_REASON_TEXT);
    let with_item = projection(
        runs,
        json!([error_item("r1", "prompt-error", "bad prompt")]),
    );
    let notice = model
        .notice("t1", 1, failed_presented(), Some(&with_item))
        .expect("notice");
    assert_eq!(notice.text, "The run failed: Agent error: bad prompt");
}

#[test]
fn b47_a15_close_key_is_thread_and_run_and_stays_until_quit() {
    let mut model = RunFailureNoticeModel::new();
    let data = projection(json!([]), json!([error_item("r1", "tag", "reason")]));
    model.close("t1", "r1");
    assert!(
        model
            .notice("t1", 1, failed_presented(), Some(&data))
            .is_none()
    );
    let notice = model
        .notice("t2", 1, failed_presented(), Some(&data))
        .expect("other thread");
    assert_eq!(notice.thread_id, "t2");
    assert_eq!(notice.run_id, "r1");
    let mut second = failed_presented();
    if let Some(run) = second.as_mut() {
        run.run_id = "r2";
    }
    let notice = model.notice("t1", 1, second, Some(&data)).expect("new run");
    assert_eq!(notice.run_id, "r2");
    assert!(model.is_closed("t1", "r1"));
    assert!(!model.is_closed("t2", "r1"));
}

#[test]
fn b47_queued_wait_keeps_notice_and_next_start_clears_it() {
    let mut model = RunFailureNoticeModel::new();
    let items = json!([error_item("r1", "tag", "reason")]);
    let queued = projection(
        json!([
            {"run_id": "r1", "ordinal": 1, "status": "failed"},
            {"run_id": "r2", "ordinal": 2, "status": "queued"}
        ]),
        items.clone(),
    );
    let presented = Some(PresentedRunRef {
        run_id: "r2",
        status: "queued",
    });
    assert_eq!(
        model
            .notice("t1", 1, presented, Some(&queued))
            .expect("notice")
            .run_id,
        "r1"
    );
    let started = projection(
        json!([
            {"run_id": "r1", "ordinal": 1, "status": "failed"},
            {"run_id": "r2", "ordinal": 2, "status": "preparing"}
        ]),
        items,
    );
    for status in ["preparing", "starting", "running"] {
        let presented = Some(PresentedRunRef {
            run_id: "r2",
            status,
        });
        assert!(model.notice("t1", 1, presented, Some(&started)).is_none());
    }
}

#[test]
fn b47_plain_text_control_pictures_and_full_copy_text() {
    let mut model = RunFailureNoticeModel::new();
    let long = format!("first\u{0000}line\nsecond {}", "x".repeat(300));
    let data = projection(json!([]), json!([error_item("r1", "tag", &long)]));
    let notice = model
        .notice("t1", 1, failed_presented(), Some(&data))
        .expect("notice");
    assert!(notice.text.contains('\u{2400}'));
    assert!(!notice.text.contains('\n'));
    assert!(!notice.text.contains('\u{0000}'));
    assert_eq!(notice.display.chars().count(), texts::DISPLAY_MAX_CHARS);
    assert!(notice.display.ends_with(texts::ELLIPSIS));
    assert_eq!(notice.display, texts::display_text(&notice.text));
}

#[test]
fn b47_debug_hides_reason_and_long_reason_stays_bounded() {
    let mut model = RunFailureNoticeModel::new();
    let secret = "secret-reason-value";
    let long = format!("{secret}{}", "z".repeat(100_000));
    let data = projection(json!([]), json!([error_item("r1", "agent-error", &long)]));
    let notice = model
        .notice("t1", 1, failed_presented(), Some(&data))
        .expect("notice");
    let debug = format!("{notice:?}");
    assert!(!debug.contains(secret));
    assert_eq!(notice.display.chars().count(), texts::DISPLAY_MAX_CHARS);
    assert!(notice.text.len() > 100_000);
}

#[test]
fn b47_no_presented_run_queued_first_or_unknown_status_gives_no_notice() {
    let mut model = RunFailureNoticeModel::new();
    let data = projection(json!([]), json!([]));
    assert!(model.notice("t1", 1, None, Some(&data)).is_none());
    let queued = Some(PresentedRunRef {
        run_id: "r1",
        status: "queued",
    });
    assert!(model.notice("t1", 1, queued, Some(&data)).is_none());
    let unknown = Some(PresentedRunRef {
        run_id: "r1",
        status: "new-state",
    });
    assert!(model.notice("t1", 1, unknown, Some(&data)).is_none());
}

#[test]
fn b47_last_error_item_of_the_run_gives_the_reason() {
    let mut model = RunFailureNoticeModel::new();
    let data = projection(
        json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]),
        json!([
            error_item("r1", "first", "earlier"),
            error_item("r1", "last", "final")
        ]),
    );
    let notice = model
        .notice("t1", 1, failed_presented(), Some(&data))
        .expect("notice");
    assert_eq!(notice.text, "The run failed: Agent error: final");
}

#[test]
fn b47_model_cache_uses_revision_and_error_item() {
    let mut model = RunFailureNoticeModel::new();
    let data_revision_one = projection(
        json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]),
        json!([error_item("r1", "agent-error", "model refused")]),
    );
    let first = model
        .notice("t1", 1, failed_presented(), Some(&data_revision_one))
        .expect("first");
    assert_eq!(model.builds(), 1);
    let second = model
        .notice("t1", 1, failed_presented(), Some(&data_revision_one))
        .expect("second");
    assert_eq!(second, first);
    assert_eq!(model.builds(), 1);
    let changed = projection(
        json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]),
        json!([error_item("r1", "agent-error", "another reason")]),
    );
    let third = model
        .notice("t1", 2, failed_presented(), Some(&changed))
        .expect("third");
    assert_eq!(third.text, "The run failed: Agent error: another reason");
    assert_eq!(model.builds(), 2);
    let same_revision_changed_item = projection(
        json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]),
        json!([error_item("r1", "agent-error", "third reason")]),
    );
    let fourth = model
        .notice(
            "t1",
            2,
            failed_presented(),
            Some(&same_revision_changed_item),
        )
        .expect("fourth");
    assert_eq!(fourth.text, "The run failed: Agent error: third reason");
    assert_eq!(model.builds(), 3);
    let fifth = model
        .notice(
            "t1",
            2,
            failed_presented(),
            Some(&same_revision_changed_item),
        )
        .expect("fifth");
    assert_eq!(fifth, fourth);
    assert_eq!(model.builds(), 3);
}

fn table_runs(runs: &[TableRun]) -> Value {
    let rows: Vec<Value> = runs
        .iter()
        .enumerate()
        .map(|(index, (status, started_at))| {
            let ordinal = index + 1;
            json!({
                "run_id": format!("r{ordinal}"),
                "ordinal": ordinal,
                "status": status,
                "started_at": started_at
            })
        })
        .collect();
    Value::Array(rows)
}

type TableRun = (&'static str, Option<&'static str>);

const STARTED: Option<&str> = Some("t");

const NOTICE_TABLE: [(&[TableRun], Option<&str>); 8] = [
    (
        &[("failed", STARTED), ("running", STARTED), ("queued", None)],
        None,
    ),
    (
        &[
            ("failed", STARTED),
            ("completed", STARTED),
            ("queued", None),
        ],
        None,
    ),
    (
        &[("failed", STARTED), ("cancelled", None), ("queued", None)],
        Some("r1"),
    ),
    (
        &[
            ("failed", STARTED),
            ("cancelled", STARTED),
            ("queued", None),
        ],
        None,
    ),
    (
        &[
            ("failed", STARTED),
            ("interrupted", STARTED),
            ("queued", None),
        ],
        None,
    ),
    (
        &[("failed", STARTED), ("queued", None), ("queued", None)],
        Some("r1"),
    ),
    (
        &[
            ("failed", STARTED),
            ("completed", STARTED),
            ("failed", STARTED),
            ("queued", None),
        ],
        Some("r3"),
    ),
    (&[("failed", STARTED)], Some("r1")),
];

#[test]
fn b47_newest_started_run_before_the_queued_run_decides_the_notice() {
    for (runs, expected) in NOTICE_TABLE {
        let mut model = RunFailureNoticeModel::new();
        let presented_id = format!("r{}", runs.len());
        let presented = Some(PresentedRunRef {
            run_id: &presented_id,
            status: runs.last().map_or("", |run| run.0),
        });
        let data = projection(table_runs(runs), json!([]));
        let notice = model.notice("t1", 1, presented, Some(&data));
        assert_eq!(
            notice.as_ref().map(|found| found.run_id.as_str()),
            expected,
            "{runs:?}"
        );
    }
}
