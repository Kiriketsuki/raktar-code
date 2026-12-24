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
    let model = RunFailureNoticeModel::new();
    let items = json!([
        error_item("r0", "old-error", "old message"),
        error_item("r1", "agent-error", "model refused")
    ]);
    let data = projection(
        json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]),
        items,
    );
    let notice = model
        .notice(failed_presented(), Some(&data))
        .expect("notice");
    assert_eq!(notice.id, stop_texts::RUN_FAILURE_NOTICE_ID);
    assert_eq!(notice.run_id, "r1");
    assert_eq!(notice.reason.as_deref(), Some("agent-error: model refused"));
    assert_eq!(notice.text, "The run failed: agent-error: model refused");
}

#[test]
fn b47_no_error_item_shows_plain_text_then_reason_arrives() {
    let model = RunFailureNoticeModel::new();
    let runs = json!([{"run_id": "r1", "ordinal": 1, "status": "failed"}]);
    let empty = projection(runs.clone(), json!([]));
    let notice = model
        .notice(failed_presented(), Some(&empty))
        .expect("notice");
    assert_eq!(notice.reason, None);
    assert_eq!(notice.text, stop_texts::RUN_FAILURE_NO_REASON_TEXT);
    let with_item = projection(
        runs,
        json!([error_item("r1", "prompt-error", "bad prompt")]),
    );
    let notice = model
        .notice(failed_presented(), Some(&with_item))
        .expect("notice");
    assert_eq!(notice.reason.as_deref(), Some("prompt-error: bad prompt"));
}

#[test]
fn b47_a15_close_mark_belongs_to_run_id_and_stays_until_quit() {
    let mut model = RunFailureNoticeModel::new();
    let data = projection(json!([]), json!([error_item("r1", "tag", "reason")]));
    model.close("r1");
    assert!(model.notice(failed_presented(), Some(&data)).is_none());
    let mut second = failed_presented();
    if let Some(run) = second.as_mut() {
        run.run_id = "r2";
    }
    let notice = model.notice(second, Some(&data)).expect("new notice");
    assert_eq!(notice.run_id, "r2");
    assert!(model.is_closed("r1"));
    assert!(!model.is_closed("r2"));
    assert!(model.notice(failed_presented(), Some(&data)).is_none());
}

#[test]
fn b47_notice_goes_away_when_next_run_starts_not_when_queued_waits() {
    let model = RunFailureNoticeModel::new();
    let waiting = projection(
        json!([
            {"run_id": "r1", "ordinal": 1, "status": "failed"},
            {"run_id": "r2", "ordinal": 2, "status": "queued"}
        ]),
        json!([error_item("r1", "tag", "reason")]),
    );
    let queued = Some(PresentedRunRef {
        run_id: "r2",
        status: "queued",
    });
    let notice = model
        .notice(queued, Some(&waiting))
        .expect("notice remains");
    assert_eq!(notice.run_id, "r1");
    let started = projection(
        json!([
            {"run_id": "r1", "ordinal": 1, "status": "failed"},
            {"run_id": "r2", "ordinal": 2, "status": "preparing"}
        ]),
        json!([error_item("r1", "tag", "reason")]),
    );
    let preparing = Some(PresentedRunRef {
        run_id: "r2",
        status: "preparing",
    });
    assert!(model.notice(preparing, Some(&started)).is_none());
    assert!(
        model
            .notice(
                Some(PresentedRunRef {
                    run_id: "r2",
                    status: "running",
                }),
                Some(&started)
            )
            .is_none()
    );
}

#[test]
fn b47_long_reason_is_cut_and_markdown_stays_plain_text() {
    let model = RunFailureNoticeModel::new();
    let long = format!("**boom**{}", "x".repeat(300));
    let data = projection(json!([]), json!([error_item("r1", "tag", &long)]));
    let notice = model
        .notice(failed_presented(), Some(&data))
        .expect("notice");
    let reason = notice.reason.expect("reason");
    assert!(reason.ends_with("..."));
    assert_eq!(reason.chars().count(), RUN_FAILURE_REASON_MAX_CHARS + 3);
    assert!(reason.contains("**boom**"));
    assert_eq!(cut_plain_text("short", 10), "short");
}

#[test]
fn b47_no_presented_run_or_queued_first_run_gives_no_notice() {
    let model = RunFailureNoticeModel::new();
    let data = projection(json!([]), json!([]));
    assert!(model.notice(None, Some(&data)).is_none());
    let queued = Some(PresentedRunRef {
        run_id: "r1",
        status: "queued",
    });
    assert!(model.notice(queued, Some(&data)).is_none());
    let unknown = Some(PresentedRunRef {
        run_id: "r1",
        status: "new-state",
    });
    assert!(model.notice(unknown, Some(&data)).is_none());
}
