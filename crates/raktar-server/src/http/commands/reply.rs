//! Wire replies and rejections for command operations.

use axum::response::Response;
use raktar_core::binding_rules::{BINDING_LIST_FULL_REASON, BindingProblem, BindingRule};
use raktar_core::{Reply, RunReply};
use raktar_messages::{LocalAgentSettings, ToValue};
use raktar_wire::{
    ErrorPayload, ErrorTag, PAYLOAD_FIELD_ACTION, PAYLOAD_FIELD_CHORD, PAYLOAD_FIELD_CONDITION,
    PAYLOAD_FIELD_CURSOR, PAYLOAD_FIELD_DISPLAY_NAME, PAYLOAD_FIELD_OUTCOME, PAYLOAD_FIELD_PROJECT,
    PAYLOAD_FIELD_PROJECTION, PAYLOAD_FIELD_PROVIDER_RECORDS, PAYLOAD_FIELD_REASON,
    PAYLOAD_FIELD_REPEAT, PAYLOAD_FIELD_SETTINGS, PAYLOAD_FIELD_SHARED_THREAD_IDS,
    PAYLOAD_FIELD_THREAD_ID, RETIRE_BLOCKED, SETTINGS_FILE_NOT_REJECTED, SETTINGS_FILE_REJECTED,
};
use serde_json::{Map, Value, json};

use super::super::respond;
use crate::command_task::{
    CommandOutcome, Rejection, RunCommandOutcome, SettingsSaveOutcome, ThreadCreateOutcome,
    ThreadCreateReply,
};
use crate::environment_parts;
use crate::thread_parts::{ThreadProjection, core_value_json};

const CONFLICT_TAG: &str = "conflict";
const THREAD_EXISTS_TAG: &str = "thread-exists";
const PROJECT_EXISTS_TAG: &str = "project-exists";
const WORKSPACE_ROOT_TAKEN_TAG: &str = "project-workspace-root-taken";
const PROVIDER_DISABLED_TAG: &str = "provider-disabled";
const UNKNOWN_THREAD_TAG: &str = "unknown-thread";
const NOT_FOUND_TAG: &str = "not-found";
const UNKNOWN_PROJECT_TAG: &str = "unknown-project";
const UNKNOWN_PROVIDER_TAG: &str = "unknown-provider";
const UNKNOWN_REQUEST_TAG: &str = "unknown-request";
const REQUEST_ENDED_TAG: &str = "request-ended";
const REQUEST_UNAVAILABLE_TAG: &str = "request-unavailable";
const SUPERSEDED_TAG: &str = "superseded";
const RUN_NOT_QUEUED_TAG: &str = "run-not-queued";

const CONFLICT_REASONS: &[&str] = &[
    CONFLICT_TAG,
    THREAD_EXISTS_TAG,
    PROJECT_EXISTS_TAG,
    WORKSPACE_ROOT_TAKEN_TAG,
    PROVIDER_DISABLED_TAG,
    REQUEST_ENDED_TAG,
    REQUEST_UNAVAILABLE_TAG,
    SUPERSEDED_TAG,
    RUN_NOT_QUEUED_TAG,
    RETIRE_BLOCKED,
];
const NOT_FOUND_REASONS: &[&str] = &[
    UNKNOWN_THREAD_TAG,
    NOT_FOUND_TAG,
    UNKNOWN_PROJECT_TAG,
    UNKNOWN_PROVIDER_TAG,
    UNKNOWN_REQUEST_TAG,
];

/// Build the reply or rejection response for one command outcome.
pub(crate) fn outcome_response(
    id: Option<String>,
    name: &str,
    outcome: CommandOutcome,
) -> Response {
    match outcome {
        CommandOutcome::Accepted { reply, cursor } => accepted_response(id, name, *reply, cursor),
        CommandOutcome::Rejected { rejection, .. } => rejected_response(id, name, rejection),
    }
}

fn accepted_response(id: Option<String>, name: &str, reply: Reply, cursor: i64) -> Response {
    match reply {
        Reply::ServerSettingsSaved { display_name } => respond::reply_response(
            id,
            name,
            json!({
                PAYLOAD_FIELD_CURSOR: cursor,
                PAYLOAD_FIELD_SETTINGS: { PAYLOAD_FIELD_DISPLAY_NAME: display_name },
            }),
        ),
        Reply::BindingRuleSaved {
            effective,
            problems,
        }
        | Reply::BindingRuleReset {
            effective,
            problems,
        } => binding_rules_response(id, name, cursor, &effective, &problems),
        Reply::ProjectCreated { project } => project_created_response(id, name, &project, cursor),
        Reply::ThreadCreated { thread } => thread_created_response(id, name, thread, cursor),
        Reply::ThreadRenamed
        | Reply::ThreadDeleted
        | Reply::ThreadRetired
        | Reply::ThreadPermissionModeSet
        | Reply::ThreadVisited
        | Reply::ThreadMarkedUnread => {
            respond::reply_response(id, name, json!({ PAYLOAD_FIELD_CURSOR: cursor }))
        }
    }
}

fn binding_rules_response(
    id: Option<String>,
    name: &str,
    cursor: i64,
    effective: &[BindingRule],
    problems: &[BindingProblem],
) -> Response {
    let payload = json!({
        PAYLOAD_FIELD_CURSOR: cursor,
        "effective": effective.iter().map(rule_json).collect::<Vec<_>>(),
        "problems": problems.iter().map(problem_json).collect::<Vec<_>>(),
    });
    respond::reply_response(id, name, payload)
}

fn thread_created_response(
    id: Option<String>,
    name: &str,
    thread: raktar_messages::ThreadRecord,
    cursor: i64,
) -> Response {
    let projection = match minimal_projection(thread, cursor) {
        Ok(projection) => projection,
        Err(()) => return respond::internal_error_response(id, name),
    };
    let Ok(projection_json) = projection_json(&projection) else {
        return respond::internal_error_response(id, name);
    };
    let payload = json!({
        PAYLOAD_FIELD_CURSOR: cursor,
        PAYLOAD_FIELD_THREAD_ID: projection.thread.thread_id.clone(),
        PAYLOAD_FIELD_PROJECTION: projection_json,
        PAYLOAD_FIELD_REPEAT: false,
    });
    respond::reply_response(id, name, payload)
}

fn minimal_projection(
    thread: raktar_messages::ThreadRecord,
    cursor: i64,
) -> Result<ThreadProjection, ()> {
    let position = u64::try_from(cursor).map_err(|_| ())?;
    Ok(ThreadProjection {
        thread,
        runs: Vec::new(),
        attempts: Vec::new(),
        pending_requests: Vec::new(),
        items: Vec::new(),
        has_older_items: false,
        older_page_token: None,
        position,
        capability_report: Some(raktar_messages::CapabilityReport::acp_base()),
    })
}

fn project_created_response(
    id: Option<String>,
    name: &str,
    project: &raktar_messages::ProjectRecord,
    cursor: i64,
) -> Response {
    let Ok(project_json) = core_value_json(&project.to_value()) else {
        return respond::internal_error_response(id, name);
    };
    respond::reply_response(
        id,
        name,
        json!({
            PAYLOAD_FIELD_CURSOR: cursor,
            PAYLOAD_FIELD_PROJECT: project_json,
        }),
    )
}

pub(crate) fn thread_create_response(
    id: Option<String>,
    name: &str,
    reply: ThreadCreateReply,
    projection: Option<ThreadProjection>,
) -> Response {
    let repeat = reply.repeat;
    match reply.outcome {
        ThreadCreateOutcome::Accepted {
            thread_id,
            projection: fallback,
            cursor,
        } => {
            let projection_result = match projection {
                Some(projection) => projection_json(&projection),
                None => projection_json(&fallback),
            };
            let Ok(projection) = projection_result else {
                return respond::internal_error_response(id, name);
            };
            respond::reply_response(
                id,
                name,
                json!({
                    PAYLOAD_FIELD_CURSOR: cursor,
                    PAYLOAD_FIELD_THREAD_ID: thread_id,
                    PAYLOAD_FIELD_PROJECTION: projection,
                    PAYLOAD_FIELD_REPEAT: repeat,
                }),
            )
        }
        ThreadCreateOutcome::Rejected { rejection, .. } => rejected_response(id, name, rejection),
    }
}

pub(crate) fn run_command_response(
    id: Option<String>,
    name: &str,
    outcome: RunCommandOutcome,
) -> Response {
    match outcome {
        RunCommandOutcome::Accepted { reply, cursor } => match reply {
            RunReply::MessageSent { .. }
            | RunReply::QueuedMessageEdited { .. }
            | RunReply::QueuedMessageRemoved { .. }
            | RunReply::ThreadStopped { .. }
            | RunReply::ApprovalRequestAnswered { .. } => {
                respond::reply_response(id, name, json!({ PAYLOAD_FIELD_CURSOR: cursor }))
            }
            RunReply::ThreadEmergencyStopped { outcome } => respond::reply_response(
                id,
                name,
                json!({
                    PAYLOAD_FIELD_CURSOR: cursor,
                    PAYLOAD_FIELD_OUTCOME: outcome.as_str(),
                    PAYLOAD_FIELD_SHARED_THREAD_IDS: Vec::<String>::new(),
                }),
            ),
            _ => respond::internal_error_response(id, name),
        },
        RunCommandOutcome::Rejected { rejection, .. } => rejected_response(id, name, rejection),
    }
}

pub(crate) fn settings_save_response(
    id: Option<String>,
    name: &str,
    outcome: SettingsSaveOutcome,
    cursor: Option<i64>,
) -> Response {
    match outcome {
        SettingsSaveOutcome::Saved(settings) => {
            let Some(cursor) = cursor else {
                return respond::internal_error_response(id, name);
            };
            settings_saved_response(id, name, settings, cursor)
        }
        SettingsSaveOutcome::Rejected(rejection) => rejected_response(id, name, rejection),
    }
}

fn settings_saved_response(
    id: Option<String>,
    name: &str,
    settings: LocalAgentSettings,
    cursor: i64,
) -> Response {
    let view = environment_parts::local_agent_settings_view(settings);
    let Ok(view_json) = serde_json::to_value(view) else {
        return respond::internal_error_response(id, name);
    };
    respond::reply_response(
        id,
        name,
        json!({
            PAYLOAD_FIELD_CURSOR: cursor,
            PAYLOAD_FIELD_SETTINGS: view_json,
        }),
    )
}

pub(crate) fn check_request_records_response(
    id: Option<String>,
    name: &str,
    cursor: i64,
    records: Value,
) -> Response {
    respond::reply_response(
        id,
        name,
        json!({
            PAYLOAD_FIELD_CURSOR: cursor,
            PAYLOAD_FIELD_PROVIDER_RECORDS: records,
        }),
    )
}

pub(crate) fn rejected_response(id: Option<String>, name: &str, rejection: Rejection) -> Response {
    if rejection.tag == BINDING_LIST_FULL_REASON {
        return respond::conflict_with_reason(
            id,
            name,
            BINDING_LIST_FULL_REASON,
            &rejection.message,
        );
    }
    if rejection.tag == SETTINGS_FILE_REJECTED {
        return respond::conflict_with_reason(id, name, SETTINGS_FILE_REJECTED, &rejection.message);
    }
    if rejection.tag == SETTINGS_FILE_NOT_REJECTED {
        return respond::conflict_with_reason(
            id,
            name,
            SETTINGS_FILE_NOT_REJECTED,
            &rejection.message,
        );
    }
    if CONFLICT_REASONS.contains(&rejection.tag.as_str()) {
        return respond::conflict_with_reason(id, name, &rejection.tag, &rejection.message);
    }
    if NOT_FOUND_REASONS.contains(&rejection.tag.as_str()) {
        let payload =
            respond::reason_payload(ErrorTag::NotFound, &rejection.message, &rejection.tag);
        return respond::error_response(id, name, payload);
    }
    invalid_rejection_response(id, name, &rejection)
}

fn invalid_rejection_response(id: Option<String>, name: &str, rejection: &Rejection) -> Response {
    let mut details = Map::new();
    details.insert(
        PAYLOAD_FIELD_REASON.to_string(),
        Value::String(rejection.tag.clone()),
    );
    let payload = ErrorPayload::new(ErrorTag::InvalidRequest, rejection.message.clone())
        .with_details(details);
    respond::error_response(id, name, payload)
}

fn projection_json(projection: &ThreadProjection) -> Result<Value, ()> {
    serde_json::to_value(projection).map_err(|_| ())
}

fn rule_json(binding: &BindingRule) -> Value {
    let mut map = Map::new();
    map.insert(
        PAYLOAD_FIELD_ACTION.to_string(),
        Value::String(binding.action.clone()),
    );
    map.insert(
        PAYLOAD_FIELD_CHORD.to_string(),
        Value::String(binding.chord.clone()),
    );
    if let Some(condition) = &binding.condition {
        map.insert(
            PAYLOAD_FIELD_CONDITION.to_string(),
            Value::String(condition.clone()),
        );
    }
    Value::Object(map)
}

fn problem_json(problem: &BindingProblem) -> Value {
    json!({
        "kind": problem.kind.as_str(),
        "place": problem.place,
        "message": problem.message.as_str(),
    })
}
