use raktar_core::{
    ACTIVITY_ITEM_STATUS_CANCELLED, ACTIVITY_ITEM_STATUS_COMPLETED, ACTIVITY_ITEM_TYPE_ERROR,
    ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_NOTICE, ATTEMPT_REASON_INITIAL,
    ATTEMPT_REASON_STEER_RESTART, ATTEMPT_STATUS_COMPLETED, ATTEMPT_STATUS_SUPERSEDED,
    FIRST_ATTEMPT_ORDINAL, MESSAGE_MAKER_AGENT, MESSAGE_MAKER_USER, is_open_item_status,
};
use serde_json::Value;

pub const STEER_FORM_ACTIVE: &str = "active_steering";
pub const STEER_FORM_RESTART: &str = "steer_restart";

const SECOND_ATTEMPT_ORDINAL: u64 = 2;
const ZERO_COUNT: usize = 0;
const UNKNOWN_ORDINAL: u64 = 0;
const REACTIVATION_LOAD: &str = "session/load";
const REACTIVATION_RESUME_OR_RECORD: &str = "session/resume_or_same_record";

pub struct SteerSummary {
    pub steer_form: &'static str,
    pub attempt_summary: Vec<String>,
    pub old_statuses: Vec<String>,
    pub old_texts: Vec<String>,
    pub new_texts: Vec<String>,
}

pub struct SettingsSaveSummary {
    pub same_record: bool,
    pub reactivation_method: &'static str,
    pub notice_count: usize,
    pub agent_texts: Vec<String>,
}

pub fn verify_steer_projection(
    projection: &Value,
    run_id: &str,
    initial_message_id: &str,
    steer_message_id: &str,
    expected_word: &str,
) -> SteerSummary {
    let run = find_run(projection, run_id);
    assert_eq!(
        run["status"], ACTIVITY_ITEM_STATUS_COMPLETED,
        "steered run did not complete: {run}"
    );
    assert!(
        !run_has_error_item(projection, run_id),
        "steered run recorded an error item: {projection}"
    );
    let steer_form = steer_form_from_capabilities(projection);
    let steer_ordinal =
        verify_steer_user_items(projection, run_id, initial_message_id, steer_message_id);
    let attempts = run["attempts"]
        .as_array()
        .expect("run attempts must be a JSON array");
    let attempt_summary = attempt_summaries(attempts);
    match steer_form {
        STEER_FORM_RESTART => verify_steer_restart(
            projection,
            run_id,
            attempts,
            attempt_summary,
            steer_ordinal,
            expected_word,
        ),
        STEER_FORM_ACTIVE => verify_active_steer(
            projection,
            run_id,
            attempts,
            attempt_summary,
            steer_ordinal,
            expected_word,
        ),
        other => panic!("unexpected steer form: {other}"),
    }
}

fn steer_form_from_capabilities(projection: &Value) -> &'static str {
    let turns = &projection["capability_report"]["turns"];
    let active = turns["active_steering"].as_bool().unwrap_or(false);
    let restart = turns["steer_by_interrupt_and_restart"]
        .as_bool()
        .unwrap_or(false);
    let interrupt = turns["interrupt"].as_bool().unwrap_or(false);
    if active {
        STEER_FORM_ACTIVE
    } else if restart && interrupt {
        STEER_FORM_RESTART
    } else {
        panic!("capabilities report no supported steer form: {turns}")
    }
}

fn verify_steer_user_items(
    projection: &Value,
    run_id: &str,
    initial_message_id: &str,
    steer_message_id: &str,
) -> u64 {
    let initial = find_item(projection, initial_message_id);
    let steer = find_item(projection, steer_message_id);
    assert_eq!(initial["run_id"].as_str(), Some(run_id));
    assert!(initial["attempt_id"].is_null());
    assert_eq!(steer["run_id"].as_str(), Some(run_id));
    assert!(steer["attempt_id"].is_null());
    let initial_ordinal = initial["ordinal"].as_u64().expect("initial ordinal");
    let steer_ordinal = steer["ordinal"].as_u64().expect("steer ordinal");
    assert!(
        steer_ordinal > initial_ordinal,
        "steer message ordinal {steer_ordinal} did not follow initial {initial_ordinal}"
    );
    steer_ordinal
}

fn verify_steer_restart(
    projection: &Value,
    run_id: &str,
    attempts: &[Value],
    attempt_summary: Vec<String>,
    steer_ordinal: u64,
    expected_word: &str,
) -> SteerSummary {
    let [first, second] = attempts else {
        panic!("steer restart expected two attempts: {attempts:?}");
    };
    assert_eq!(first["ordinal"].as_u64(), Some(FIRST_ATTEMPT_ORDINAL));
    assert_eq!(first["status"], ATTEMPT_STATUS_SUPERSEDED);
    assert_eq!(first["reason"], ATTEMPT_REASON_INITIAL);
    assert_eq!(second["ordinal"].as_u64(), Some(SECOND_ATTEMPT_ORDINAL));
    assert_eq!(second["status"], ATTEMPT_STATUS_COMPLETED);
    assert_eq!(second["reason"], ATTEMPT_REASON_STEER_RESTART);
    let first_id = first["attempt_id"].as_str().expect("first attempt id");
    let second_id = second["attempt_id"].as_str().expect("second attempt id");
    assert_ne!(first_id, second_id);
    verify_steer_restart_items(
        projection,
        run_id,
        first_id,
        second_id,
        attempt_summary,
        steer_ordinal,
        expected_word,
    )
}

fn verify_steer_restart_items(
    projection: &Value,
    run_id: &str,
    first_id: &str,
    second_id: &str,
    attempt_summary: Vec<String>,
    steer_ordinal: u64,
    expected_word: &str,
) -> SteerSummary {
    let items = non_user_run_items(projection, run_id);
    let old_items: Vec<&Value> = items
        .iter()
        .copied()
        .filter(|item| item["attempt_id"].as_str() == Some(first_id))
        .collect();
    let new_items: Vec<&Value> = items
        .iter()
        .copied()
        .filter(|item| item["attempt_id"].as_str() == Some(second_id))
        .collect();
    assert!(!old_items.is_empty(), "superseded attempt had no items");
    assert!(!new_items.is_empty(), "steer restart attempt had no items");
    assert_eq!(items.len(), old_items.len() + new_items.len());
    assert_old_attempt_cancelled(&old_items, steer_ordinal);
    assert!(
        new_items.iter().all(|item| item["ordinal"]
            .as_u64()
            .is_some_and(|ord| ord > steer_ordinal)),
        "new attempt items must come after the steer message"
    );
    let new_texts = completed_agent_texts(&new_items);
    assert_answers_expected(&new_texts, expected_word, STEER_FORM_RESTART);
    SteerSummary {
        steer_form: STEER_FORM_RESTART,
        attempt_summary,
        old_statuses: item_statuses(&old_items),
        old_texts: item_texts(&old_items),
        new_texts,
    }
}

fn assert_old_attempt_cancelled(old_items: &[&Value], steer_ordinal: u64) {
    assert!(
        old_items.iter().all(|item| item["ordinal"]
            .as_u64()
            .is_some_and(|ord| ord < steer_ordinal)),
        "old attempt items must come before the steer message"
    );
    let mut saw_cancelled = false;
    for item in old_items {
        let status = item["status"].as_str().unwrap_or("");
        assert!(!is_open_item_status(status), "old item stayed open: {item}");
        assert!(
            status == ACTIVITY_ITEM_STATUS_CANCELLED || status == ACTIVITY_ITEM_STATUS_COMPLETED,
            "unexpected old attempt item status: {item}"
        );
        if status == ACTIVITY_ITEM_STATUS_CANCELLED {
            saw_cancelled = true;
        }
    }
    assert!(
        saw_cancelled,
        "superseded attempt had no cancelled item: {old_items:?}"
    );
}

fn verify_active_steer(
    projection: &Value,
    run_id: &str,
    attempts: &[Value],
    attempt_summary: Vec<String>,
    steer_ordinal: u64,
    expected_word: &str,
) -> SteerSummary {
    let [only] = attempts else {
        panic!("active steering expected one attempt: {attempts:?}");
    };
    assert_eq!(only["status"], ATTEMPT_STATUS_COMPLETED);
    let items = non_user_run_items(projection, run_id);
    let old_items: Vec<&Value> = items
        .iter()
        .copied()
        .filter(|item| {
            item["ordinal"]
                .as_u64()
                .is_some_and(|ord| ord < steer_ordinal)
        })
        .collect();
    let new_items: Vec<&Value> = items
        .iter()
        .copied()
        .filter(|item| {
            item["ordinal"]
                .as_u64()
                .is_some_and(|ord| ord > steer_ordinal)
        })
        .collect();
    let new_texts = completed_agent_texts(&new_items);
    assert_answers_expected(&new_texts, expected_word, STEER_FORM_ACTIVE);
    SteerSummary {
        steer_form: STEER_FORM_ACTIVE,
        attempt_summary,
        old_statuses: item_statuses(&old_items),
        old_texts: item_texts(&old_items),
        new_texts,
    }
}

pub fn assert_idle_projection_clean(projection: &Value) {
    assert_eq!(
        projection["thread"]["status"], ACTIVITY_ITEM_STATUS_COMPLETED,
        "idle thread status changed after settings save: {}",
        projection["thread"]
    );
    let has_error = projection["items"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"] == ACTIVITY_ITEM_TYPE_ERROR)
    });
    assert!(
        !has_error,
        "idle settings save produced an error item on the thread"
    );
}

pub fn verify_settings_save_projection(
    projection: &Value,
    run_id: &str,
    before_record: Option<&str>,
    after_record: Option<&str>,
    expected_word: &str,
) -> SettingsSaveSummary {
    assert!(
        before_record.is_some(),
        "conversation record missing before idle settings save"
    );
    let same_record = before_record == after_record;
    assert_eq!(
        after_record, before_record,
        "conversation record changed after idle settings save"
    );
    let run = find_run(projection, run_id);
    assert_eq!(
        run["status"], ACTIVITY_ITEM_STATUS_COMPLETED,
        "turn after idle settings save did not complete: {run}"
    );
    assert!(
        !run_has_error_item(projection, run_id),
        "turn after idle settings save produced an error item"
    );
    let run_items = items_for_run(projection, run_id);
    let notice_count = run_items
        .iter()
        .filter(|item| item["type"] == ACTIVITY_ITEM_TYPE_NOTICE)
        .count();
    assert_eq!(
        notice_count, ZERO_COUNT,
        "turn after idle settings save added a fallback notice: {run_items:?}"
    );
    let agent_texts = completed_agent_texts(&run_items);
    assert_answers_expected(&agent_texts, expected_word, "settings_save_while_idle");
    let reactivation_method = reactivation_method_from_capabilities(projection);
    SettingsSaveSummary {
        same_record,
        reactivation_method,
        notice_count,
        agent_texts,
    }
}

fn reactivation_method_from_capabilities(projection: &Value) -> &'static str {
    let supports_load = projection["capability_report"]["conversations"]["snapshot_read"]
        .as_bool()
        .unwrap_or(false);
    if supports_load {
        REACTIVATION_LOAD
    } else {
        REACTIVATION_RESUME_OR_RECORD
    }
}

fn find_run<'a>(projection: &'a Value, run_id: &str) -> &'a Value {
    projection["runs"]
        .as_array()
        .expect("runs array")
        .iter()
        .find(|run| run["run_id"].as_str() == Some(run_id))
        .unwrap_or_else(|| panic!("missing run {run_id} in projection"))
}

fn find_item<'a>(projection: &'a Value, item_id: &str) -> &'a Value {
    projection["items"]
        .as_array()
        .expect("items array")
        .iter()
        .find(|item| item["item_id"].as_str() == Some(item_id))
        .unwrap_or_else(|| panic!("missing item {item_id} in projection"))
}

fn items_for_run<'a>(projection: &'a Value, run_id: &str) -> Vec<&'a Value> {
    projection["items"]
        .as_array()
        .expect("items array")
        .iter()
        .filter(|item| item["run_id"].as_str() == Some(run_id))
        .collect()
}

fn non_user_run_items<'a>(projection: &'a Value, run_id: &str) -> Vec<&'a Value> {
    items_for_run(projection, run_id)
        .into_iter()
        .filter(|item| {
            !(item["type"] == ACTIVITY_ITEM_TYPE_MESSAGE
                && item["body"]["maker"] == MESSAGE_MAKER_USER)
        })
        .collect()
}

fn run_has_error_item(projection: &Value, run_id: &str) -> bool {
    items_for_run(projection, run_id)
        .iter()
        .any(|item| item["type"] == ACTIVITY_ITEM_TYPE_ERROR)
}

fn completed_agent_texts(items: &[&Value]) -> Vec<String> {
    items
        .iter()
        .filter(|item| {
            item["type"] == ACTIVITY_ITEM_TYPE_MESSAGE
                && item["body"]["maker"] == MESSAGE_MAKER_AGENT
                && item["status"] == ACTIVITY_ITEM_STATUS_COMPLETED
        })
        .filter_map(|item| item["body"]["text"].as_str().map(str::to_string))
        .collect()
}

fn item_texts(items: &[&Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| item["body"]["text"].as_str().map(str::to_string))
        .collect()
}

fn item_statuses(items: &[&Value]) -> Vec<String> {
    items
        .iter()
        .map(|item| {
            let kind = item["type"].as_str().unwrap_or("unknown");
            let status = item["status"].as_str().unwrap_or("unknown");
            format!("{kind}:{status}")
        })
        .collect()
}

fn attempt_summaries(attempts: &[Value]) -> Vec<String> {
    attempts
        .iter()
        .map(|attempt| {
            let ordinal = attempt["ordinal"].as_u64().unwrap_or(UNKNOWN_ORDINAL);
            let reason = attempt["reason"].as_str().unwrap_or("unknown");
            let status = attempt["status"].as_str().unwrap_or("unknown");
            format!("{ordinal}:{reason}:{status}")
        })
        .collect()
}

fn assert_answers_expected(texts: &[String], expected_word: &str, step: &str) {
    assert!(
        !texts.is_empty(),
        "{step} produced no completed agent message"
    );
    assert!(
        texts.iter().any(|text| text.contains(expected_word)),
        "{step} answer did not contain {expected_word}: {texts:?}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::real_agent_support::steer_and_settings::is_running_agent_message_frame;
    use raktar_core::{
        ACTIVITY_ITEM_STATUS_RUNNING, LOCAL_PROVIDER_ID, PERMISSION_MODE_ASK_FIRST,
        THREAD_STATUS_COMPLETED,
    };
    use raktar_messages::{
        ActivityItemRecord, AttemptRecord, CapabilityReport, RunRecord, ThreadRecord,
        Value as CoreValue,
    };
    use raktar_server::thread_parts::ThreadProjection;
    use raktar_wire::{Envelope, EnvelopeKind};
    use serde_json::json;

    const TEST_TIME: &str = "2027-01-01T00:00:00Z";
    const TEST_THREAD: &str = "thread-test";
    const TEST_PROJECT: &str = "project-test";
    const TEST_RUN: &str = "run-1";
    const TEST_CONV: &str = "conv-1";
    const TEST_MODEL: &str = "default";
    const TEST_WORK_STYLE: &str = "normal_work";
    const FIRST_MSG: &str = "msg-long";
    const STEER_MSG: &str = "msg-steer";
    const EXPECTED_STEER: &str = "STEER_OK";
    const EXPECTED_SETTINGS: &str = "SETTINGS_SAVE_OK";
    const WIRE_VERSION: u32 = 1;
    const ORDINAL_1: u64 = 1;
    const ORDINAL_2: u64 = 2;
    const ORDINAL_3: u64 = 3;
    const ORDINAL_4: u64 = 4;

    fn sample_thread() -> ThreadRecord {
        ThreadRecord {
            thread_id: TEST_THREAD.to_string(),
            project_id: TEST_PROJECT.to_string(),
            title: "Test".to_string(),
            status: THREAD_STATUS_COMPLETED.to_string(),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: TEST_MODEL.to_string(),
            permission_mode: PERMISSION_MODE_ASK_FIRST.to_string(),
            work_style: TEST_WORK_STYLE.to_string(),
            retired: false,
            retired_at: None,
            created_at: TEST_TIME.to_string(),
            updated_at: TEST_TIME.to_string(),
            last_visited_at: None,
            deleted_at: None,
        }
    }

    fn sample_run(current_attempt: &str) -> RunRecord {
        RunRecord {
            run_id: TEST_RUN.to_string(),
            thread_id: TEST_THREAD.to_string(),
            ordinal: FIRST_ATTEMPT_ORDINAL,
            user_message_id: FIRST_MSG.to_string(),
            status: THREAD_STATUS_COMPLETED.to_string(),
            current_attempt: Some(current_attempt.to_string()),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: TEST_MODEL.to_string(),
            requested_at: TEST_TIME.to_string(),
            started_at: Some(TEST_TIME.to_string()),
            completed_at: Some(TEST_TIME.to_string()),
            on_hold: false,
            steer_when_running: false,
            stop_requested_at: None,
            queued_message: None,
        }
    }

    fn sample_attempt(id: &str, ordinal: u64, status: &str, reason: &str) -> AttemptRecord {
        AttemptRecord {
            attempt_id: id.to_string(),
            run_id: TEST_RUN.to_string(),
            ordinal,
            status: status.to_string(),
            reason: reason.to_string(),
            provider_conversation_id: TEST_CONV.to_string(),
            started_at: Some(TEST_TIME.to_string()),
            completed_at: Some(TEST_TIME.to_string()),
        }
    }

    fn sample_msg(
        id: &str,
        attempt_id: Option<&str>,
        ordinal: u64,
        maker: &str,
        status: &str,
        text: &str,
    ) -> ActivityItemRecord {
        ActivityItemRecord {
            item_id: id.to_string(),
            thread_id: TEST_THREAD.to_string(),
            run_id: Some(TEST_RUN.to_string()),
            attempt_id: attempt_id.map(str::to_string),
            ordinal,
            item_type: ACTIVITY_ITEM_TYPE_MESSAGE.to_string(),
            status: status.to_string(),
            body: CoreValue::Record(vec![
                ("maker".to_string(), CoreValue::Text(maker.to_string())),
                ("text".to_string(), CoreValue::Text(text.to_string())),
            ]),
            updated_at: TEST_TIME.to_string(),
        }
    }

    fn sample_projection(
        current_attempt: &str,
        attempts: Vec<AttemptRecord>,
        items: Vec<ActivityItemRecord>,
        caps: CapabilityReport,
    ) -> Value {
        let position = items.len() as u64;
        let projection = ThreadProjection {
            thread: sample_thread(),
            runs: vec![sample_run(current_attempt)],
            attempts,
            pending_requests: Vec::new(),
            items,
            has_older_items: false,
            older_page_token: None,
            position,
            capability_report: Some(caps),
        };
        serde_json::to_value(&projection).expect("encode projection")
    }

    fn user_msg(id: &str, ordinal: u64, text: &str) -> ActivityItemRecord {
        sample_msg(
            id,
            None,
            ordinal,
            MESSAGE_MAKER_USER,
            ACTIVITY_ITEM_STATUS_COMPLETED,
            text,
        )
    }

    fn agent_msg(
        id: &str,
        attempt_id: &str,
        ordinal: u64,
        status: &str,
        text: &str,
    ) -> ActivityItemRecord {
        sample_msg(
            id,
            Some(attempt_id),
            ordinal,
            MESSAGE_MAKER_AGENT,
            status,
            text,
        )
    }

    #[test]
    fn verify_steer_projection_accepts_serialized_steer_restart() {
        let attempts = vec![
            sample_attempt(
                "att-1",
                ORDINAL_1,
                ATTEMPT_STATUS_SUPERSEDED,
                ATTEMPT_REASON_INITIAL,
            ),
            sample_attempt(
                "att-2",
                ORDINAL_2,
                ATTEMPT_STATUS_COMPLETED,
                ATTEMPT_REASON_STEER_RESTART,
            ),
        ];
        let items = vec![
            user_msg(FIRST_MSG, ORDINAL_1, "Long"),
            agent_msg(
                "a-1",
                "att-1",
                ORDINAL_2,
                ACTIVITY_ITEM_STATUS_CANCELLED,
                "1. Line.",
            ),
            user_msg(STEER_MSG, ORDINAL_3, "Steer"),
            agent_msg(
                "a-2",
                "att-2",
                ORDINAL_4,
                ACTIVITY_ITEM_STATUS_COMPLETED,
                EXPECTED_STEER,
            ),
        ];
        let encoded = sample_projection("att-2", attempts, items, CapabilityReport::acp_base());
        let summary =
            verify_steer_projection(&encoded, TEST_RUN, FIRST_MSG, STEER_MSG, EXPECTED_STEER);
        assert_eq!(summary.steer_form, STEER_FORM_RESTART);
        assert_eq!(summary.old_texts, vec!["1. Line."]);
        assert_eq!(summary.new_texts, vec![EXPECTED_STEER]);
    }

    #[test]
    fn verify_steer_projection_accepts_serialized_active_steering() {
        let mut caps = CapabilityReport::acp_base();
        caps.turns.active_steering = true;
        let attempts = vec![sample_attempt(
            "att-1",
            ORDINAL_1,
            ATTEMPT_STATUS_COMPLETED,
            ATTEMPT_REASON_INITIAL,
        )];
        let items = vec![
            user_msg(FIRST_MSG, ORDINAL_1, "Long"),
            user_msg(STEER_MSG, ORDINAL_2, "Steer"),
            agent_msg(
                "a-1",
                "att-1",
                ORDINAL_3,
                ACTIVITY_ITEM_STATUS_COMPLETED,
                EXPECTED_STEER,
            ),
        ];
        let encoded = sample_projection("att-1", attempts, items, caps);
        let summary =
            verify_steer_projection(&encoded, TEST_RUN, FIRST_MSG, STEER_MSG, EXPECTED_STEER);
        assert_eq!(summary.steer_form, STEER_FORM_ACTIVE);
        assert_eq!(summary.new_texts, vec![EXPECTED_STEER]);
    }

    #[test]
    fn verify_settings_save_projection_accepts_same_record_without_notice() {
        let mut caps = CapabilityReport::acp_base();
        caps.conversations.snapshot_read = true;
        let attempts = vec![sample_attempt(
            "att-1",
            ORDINAL_1,
            ATTEMPT_STATUS_COMPLETED,
            ATTEMPT_REASON_INITIAL,
        )];
        let items = vec![agent_msg(
            "a-save",
            "att-1",
            ORDINAL_1,
            ACTIVITY_ITEM_STATUS_COMPLETED,
            "STEER_OK SETTINGS_SAVE_OK",
        )];
        let encoded = sample_projection("att-1", attempts, items, caps);
        assert_idle_projection_clean(&encoded);
        let summary = verify_settings_save_projection(
            &encoded,
            TEST_RUN,
            Some("record-1"),
            Some("record-1"),
            EXPECTED_SETTINGS,
        );
        assert!(summary.same_record);
        assert_eq!(summary.reactivation_method, REACTIVATION_LOAD);
        assert_eq!(summary.notice_count, ZERO_COUNT);
    }

    #[test]
    fn running_agent_message_frame_matches_only_running_agent_messages() {
        let running = Envelope {
            version: WIRE_VERSION,
            kind: EnvelopeKind::Update,
            id: None,
            name: "thread".to_string(),
            payload: json!({
                "event": {
                    "type": "activity_item.changed",
                    "payload": {
                        "item": {
                            "run_id": TEST_RUN,
                            "type": ACTIVITY_ITEM_TYPE_MESSAGE,
                            "status": ACTIVITY_ITEM_STATUS_RUNNING,
                            "body": { "maker": MESSAGE_MAKER_AGENT, "text": "1. Line" }
                        }
                    }
                }
            }),
        };
        assert!(is_running_agent_message_frame(&running, TEST_RUN));
        assert!(!is_running_agent_message_frame(&running, "other-run"));
    }
}
