use raktar_core::{
    ACTIVITY_ITEM_TYPE_ERROR, ACTIVITY_ITEM_TYPE_MESSAGE, ACTIVITY_ITEM_TYPE_REASONING,
    ActivityItemUpdate, MESSAGE_MAKER_AGENT, MESSAGE_ROLE_ASSISTANT, stored_activity_item_id,
};
use raktar_messages::{ActivityItemRecord, Value, record_field};

use crate::provider_worker::{
    ActivityBody, ActivityKind, ActivityStatus, PlanStepState, ProviderActivityItem,
};

const ITEM_TYPE_COMMAND: &str = "command";
const ITEM_TYPE_FILE_READ: &str = "file_read";
const ITEM_TYPE_FILE_CHANGE: &str = "file_change";
const ITEM_TYPE_SEARCH: &str = "search";
const ITEM_TYPE_WEB_SEARCH: &str = "web_search";
const ITEM_TYPE_OTHER_TOOL: &str = "other_tool";
const ITEM_TYPE_PLAN: &str = "plan";
const ITEM_TYPE_PROPOSED_PLAN: &str = "proposed_plan";
const STATUS_PENDING: &str = "pending";
const STATUS_RUNNING: &str = "running";
const STATUS_COMPLETED: &str = "completed";
const STATUS_FAILED: &str = "failed";
const STATUS_INTERRUPTED: &str = "interrupted";
const STATUS_CANCELLED: &str = "cancelled";
const STEP_PENDING: &str = "pending";
const STEP_RUNNING: &str = "running";
const STEP_COMPLETED: &str = "completed";
const FIELD_ROLE: &str = "role";
const FIELD_MAKER: &str = "maker";
const FIELD_TEXT: &str = "text";
const FIELD_CREATED_AT: &str = "created_at";
const FIELD_TITLE: &str = "title";
const FIELD_INPUT: &str = "input";
const FIELD_OUTPUT: &str = "output";
const FIELD_CHANGED_FILES: &str = "changed_files";
const FIELD_STEPS: &str = "steps";
const FIELD_STATE: &str = "state";
const FIELD_PATH: &str = "path";
const FIELD_TAG: &str = "tag";
const FIELD_CODE: &str = "code";
const FIELD_MESSAGE: &str = "message";

pub(super) struct ActivityRequest<'a> {
    pub(super) command_id: &'a str,
    pub(super) event_id: &'a str,
    pub(super) occurred_at: &'a str,
    pub(super) thread_id: &'a str,
    pub(super) run_id: &'a str,
    pub(super) attempt_id: &'a str,
    pub(super) turn_id: &'a str,
    pub(super) previous: Option<&'a ActivityItemRecord>,
    pub(super) change: &'a ProviderActivityItem,
}

pub(super) fn activity_update(request: &ActivityRequest<'_>) -> ActivityItemUpdate {
    let created_at = previous_field(request.previous, FIELD_CREATED_AT)
        .unwrap_or_else(|| request.occurred_at.to_string());
    let item_type = kind_type(request.change.kind);
    let body = activity_body(request.change, request.previous, &created_at);
    ActivityItemUpdate {
        command_id: request.command_id.to_string(),
        event_id: request.event_id.to_string(),
        occurred_at: request.occurred_at.to_string(),
        thread_id: request.thread_id.to_string(),
        run_id: request.run_id.to_string(),
        attempt_id: Some(request.attempt_id.to_string()),
        item_id: namespaced_item_id(request.turn_id, &request.change.item_id),
        item_type: item_type.to_string(),
        status: kind_status(request.change.status).to_string(),
        body,
        previous: request.previous.cloned(),
    }
}

pub(super) fn namespaced_item_id(turn_id: &str, item_id: &str) -> String {
    stored_activity_item_id(&format!("{turn_id}:{item_id}"))
}

fn kind_type(kind: ActivityKind) -> &'static str {
    match kind {
        ActivityKind::Message => ACTIVITY_ITEM_TYPE_MESSAGE,
        ActivityKind::Reasoning => ACTIVITY_ITEM_TYPE_REASONING,
        ActivityKind::Command => ITEM_TYPE_COMMAND,
        ActivityKind::FileRead => ITEM_TYPE_FILE_READ,
        ActivityKind::FileChange => ITEM_TYPE_FILE_CHANGE,
        ActivityKind::Search => ITEM_TYPE_SEARCH,
        ActivityKind::WebSearch => ITEM_TYPE_WEB_SEARCH,
        ActivityKind::OtherTool => ITEM_TYPE_OTHER_TOOL,
        ActivityKind::Plan => ITEM_TYPE_PLAN,
        ActivityKind::ProposedPlan => ITEM_TYPE_PROPOSED_PLAN,
        ActivityKind::Error => ACTIVITY_ITEM_TYPE_ERROR,
    }
}

fn kind_status(status: ActivityStatus) -> &'static str {
    match status {
        ActivityStatus::Pending => STATUS_PENDING,
        ActivityStatus::Running => STATUS_RUNNING,
        ActivityStatus::Completed => STATUS_COMPLETED,
        ActivityStatus::Failed => STATUS_FAILED,
        ActivityStatus::Interrupted => STATUS_INTERRUPTED,
        ActivityStatus::Cancelled => STATUS_CANCELLED,
        ActivityStatus::Superseded => STATUS_COMPLETED,
    }
}

fn activity_body(
    change: &ProviderActivityItem,
    previous: Option<&ActivityItemRecord>,
    created_at: &str,
) -> Value {
    match &change.body {
        ActivityBody::Text { text } | ActivityBody::TextPart { text } => {
            text_body(change.kind, text, previous, created_at)
        }
        ActivityBody::Tool {
            title,
            input,
            output,
            changed_files,
        } => tool_body(
            change.kind,
            title,
            input.as_deref(),
            output.as_deref(),
            changed_files,
            created_at,
        ),
        ActivityBody::Plan { steps } => plan_body(steps, created_at),
        ActivityBody::ProposedPlan { text, path } => {
            proposed_plan_body(text, path.as_deref(), created_at)
        }
        ActivityBody::Error { tag, code, message } => {
            error_body(tag, code.as_deref(), message, created_at)
        }
    }
}

fn text_body(
    kind: ActivityKind,
    text: &str,
    previous: Option<&ActivityItemRecord>,
    created_at: &str,
) -> Value {
    if kind == ActivityKind::Message {
        let role = previous_field(previous, FIELD_ROLE)
            .unwrap_or_else(|| MESSAGE_ROLE_ASSISTANT.to_string());
        let maker = previous_field(previous, FIELD_MAKER)
            .unwrap_or_else(|| MESSAGE_MAKER_AGENT.to_string());
        return Value::Record(vec![
            (FIELD_ROLE.to_string(), Value::Text(role)),
            (FIELD_MAKER.to_string(), Value::Text(maker)),
            (FIELD_TEXT.to_string(), Value::Text(text.to_string())),
            (
                FIELD_CREATED_AT.to_string(),
                Value::Text(created_at.to_string()),
            ),
        ]);
    }
    Value::Record(vec![
        (FIELD_TEXT.to_string(), Value::Text(text.to_string())),
        (
            FIELD_CREATED_AT.to_string(),
            Value::Text(created_at.to_string()),
        ),
    ])
}

fn tool_body(
    kind: ActivityKind,
    title: &str,
    input: Option<&str>,
    output: Option<&str>,
    changed_files: &[String],
    created_at: &str,
) -> Value {
    let mut fields = vec![
        (FIELD_TITLE.to_string(), Value::Text(title.to_string())),
        (
            FIELD_CREATED_AT.to_string(),
            Value::Text(created_at.to_string()),
        ),
    ];
    push_optional(&mut fields, FIELD_INPUT, input);
    push_optional(&mut fields, FIELD_OUTPUT, output);
    if kind == ActivityKind::FileChange && !changed_files.is_empty() {
        let files = changed_files
            .iter()
            .map(|path| Value::Text(path.clone()))
            .collect();
        fields.push((FIELD_CHANGED_FILES.to_string(), Value::List(files)));
    }
    Value::Record(fields)
}

fn plan_body(steps: &[crate::provider_worker::PlanStep], created_at: &str) -> Value {
    let steps = steps
        .iter()
        .map(|step| {
            Value::Record(vec![
                (FIELD_TEXT.to_string(), Value::Text(step.text.clone())),
                (
                    FIELD_STATE.to_string(),
                    Value::Text(step_state(step.state).to_string()),
                ),
            ])
        })
        .collect();
    Value::Record(vec![
        (FIELD_STEPS.to_string(), Value::List(steps)),
        (
            FIELD_CREATED_AT.to_string(),
            Value::Text(created_at.to_string()),
        ),
    ])
}

fn step_state(state: PlanStepState) -> &'static str {
    match state {
        PlanStepState::Pending => STEP_PENDING,
        PlanStepState::InProgress => STEP_RUNNING,
        PlanStepState::Completed => STEP_COMPLETED,
    }
}

fn proposed_plan_body(text: &str, path: Option<&str>, created_at: &str) -> Value {
    let mut fields = vec![
        (FIELD_TEXT.to_string(), Value::Text(text.to_string())),
        (
            FIELD_CREATED_AT.to_string(),
            Value::Text(created_at.to_string()),
        ),
    ];
    push_optional(&mut fields, FIELD_PATH, path);
    Value::Record(fields)
}

fn error_body(tag: &str, code: Option<&str>, message: &str, created_at: &str) -> Value {
    let mut fields = vec![
        (FIELD_TAG.to_string(), Value::Text(tag.to_string())),
        (FIELD_MESSAGE.to_string(), Value::Text(message.to_string())),
        (
            FIELD_CREATED_AT.to_string(),
            Value::Text(created_at.to_string()),
        ),
    ];
    push_optional(&mut fields, FIELD_CODE, code);
    Value::Record(fields)
}

fn push_optional(fields: &mut Vec<(String, Value)>, name: &str, text: Option<&str>) {
    if let Some(text) = text {
        fields.push((name.to_string(), Value::Text(text.to_string())));
    }
}

fn previous_field(previous: Option<&ActivityItemRecord>, name: &str) -> Option<String> {
    match previous.map(|item| record_field(&item.body, name)) {
        Some(Ok(Value::Text(text))) => Some(text.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_core::{ID_MAX_LENGTH, utf16_length};

    #[test]
    fn b152_long_agent_item_id_gets_a_stable_short_namespaced_id() {
        let agent_id = "d".repeat(2_000);
        let first = namespaced_item_id("turn-1", &agent_id);
        assert!(utf16_length(&first) <= ID_MAX_LENGTH);
        assert_eq!(namespaced_item_id("turn-1", &agent_id), first);
        let other = namespaced_item_id("turn-1", &format!("{agent_id}e"));
        assert_ne!(other, first);
        assert!(utf16_length(&other) <= ID_MAX_LENGTH);
    }
}
