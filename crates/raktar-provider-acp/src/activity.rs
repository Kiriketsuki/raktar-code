//! Plain activity item changes mapped from ACP session updates.

use std::collections::HashMap;

use agent_client_protocol::v1::schema::{
    PlanEntry, PlanEntryStatus, PlanUpdate, PlanUpdateContent, SessionUpdate, ToolCall,
    ToolCallContent, ToolCallStatus, ToolCallUpdate, ToolKind,
};

use crate::approval::input_has_field;
use crate::limits::trim_white_space;
use crate::tool_output::{
    build_tool_input, build_tool_output, command_input_text, generic_input_text,
};

mod text;

use self::text::{OpenText, TextSource};

const LEGACY_PLAN_KEY: &str = "legacy-plan";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    Message,
    Reasoning,
    Command,
    FileRead,
    FileChange,
    Search,
    WebSearch,
    OtherTool,
    Plan,
    ProposedPlan,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Interrupted,
    Cancelled,
    Superseded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityBody {
    Text {
        text: String,
    },
    /// New part of a streamed text item. The server step rule holds the full text.
    TextPart {
        text: String,
    },
    Tool {
        title: String,
        input: Option<String>,
        output: Option<String>,
        changed_files: Vec<String>,
    },
    Plan {
        steps: Vec<PlanStep>,
    },
    ProposedPlan {
        text: String,
        path: Option<String>,
    },
    Error {
        tag: String,
        code: Option<String>,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    pub text: String,
    pub state: PlanStepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStepState {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityItemChange {
    pub item_id: String,
    pub kind: ActivityKind,
    pub status: ActivityStatus,
    pub streaming: bool,
    pub body: ActivityBody,
}

#[derive(Debug, Clone)]
struct TrackedTool {
    item_id: String,
    tool_call_id: String,
    kind: ActivityKind,
    status: ActivityStatus,
    title: String,
    input_command: Option<String>,
    generic_input: Option<String>,
    command_input: Option<String>,
    input: Option<String>,
    raw_output: Option<serde_json::Value>,
    content: Vec<ToolCallContent>,
    output: Option<String>,
    changed_files: Vec<String>,
}

#[derive(Debug, Clone)]
struct TrackedPlan {
    key: String,
    item_id: String,
    kind: ActivityKind,
    status: ActivityStatus,
    body: ActivityBody,
}

pub(crate) struct ActivityMapper {
    pub(crate) next_item: u64,
    open_texts: Vec<OpenText>,
    tools: Vec<TrackedTool>,
    tool_item_ids: HashMap<String, String>,
    plans: Vec<TrackedPlan>,
}

impl ActivityMapper {
    pub(crate) fn new(next_item: u64) -> Self {
        Self {
            next_item,
            open_texts: Vec::new(),
            tools: Vec::new(),
            tool_item_ids: HashMap::new(),
            plans: Vec::new(),
        }
    }

    pub(crate) fn tool_item_id(&mut self, call_id: &str) -> Option<String> {
        let call_id = normalized_id(call_id)?;
        if let Some(existing) = self.tool_item_ids.get(&call_id) {
            return Some(existing.clone());
        }
        let item_id = self.allocate_id();
        self.tool_item_ids.insert(call_id, item_id.clone());
        Some(item_id)
    }

    #[cfg(test)]
    pub(crate) fn apply_update_with_changed_files(
        &mut self,
        update: &SessionUpdate,
        changed_files: Vec<String>,
    ) -> Vec<ActivityItemChange> {
        self.apply_update_with_plan_status(update, changed_files, None)
    }

    pub(crate) fn apply_update_with_plan_status(
        &mut self,
        update: &SessionUpdate,
        changed_files: Vec<String>,
        raw_plan_all_closed: Option<bool>,
    ) -> Vec<ActivityItemChange> {
        match update {
            SessionUpdate::AgentMessageChunk(chunk) => {
                self.text_chunk(TextSource::AgentMessage, chunk)
            }
            SessionUpdate::UserMessageChunk(chunk) => {
                self.text_chunk(TextSource::UserMessage, chunk)
            }
            SessionUpdate::AgentThoughtChunk(chunk) => {
                self.text_chunk(TextSource::Reasoning, chunk)
            }
            SessionUpdate::ToolCall(call) => self.apply_tool_call(call, changed_files),
            SessionUpdate::ToolCallUpdate(update) => self.apply_tool_update(update, changed_files),
            SessionUpdate::Plan(plan) => {
                let steps = plan_steps(&plan.entries);
                let status = plan_item_status(&plan.entries, raw_plan_all_closed);
                self.after_closing_texts(|this| {
                    Some(this.upsert_plan(
                        LEGACY_PLAN_KEY,
                        ActivityKind::Plan,
                        ActivityBody::Plan { steps },
                        status,
                    ))
                })
            }
            SessionUpdate::PlanUpdate(update) => {
                let Some(plan_id) = plan_update_id(update).and_then(|id| normalized_id(&id)) else {
                    return Vec::new();
                };
                self.after_closing_texts(|this| {
                    this.apply_plan_update(update, &plan_id, raw_plan_all_closed)
                })
            }
            SessionUpdate::PlanRemoved(removed) => {
                let Some(plan_id) = normalized_id(&removed.plan_id.to_string()) else {
                    return Vec::new();
                };
                self.after_closing_texts(|this| this.remove_plan(&plan_id))
            }
            _ => Vec::new(),
        }
    }

    fn apply_tool_call(
        &mut self,
        call: &ToolCall,
        changed_files: Vec<String>,
    ) -> Vec<ActivityItemChange> {
        let Some(call_id) = normalized_id(&call.tool_call_id.to_string()) else {
            return Vec::new();
        };
        self.after_closing_texts(|this| this.upsert_tool(call_id, call, changed_files))
    }

    fn apply_tool_update(
        &mut self,
        update: &ToolCallUpdate,
        changed_files: Vec<String>,
    ) -> Vec<ActivityItemChange> {
        let Some(call_id) = normalized_id(&update.tool_call_id.to_string()) else {
            return Vec::new();
        };
        self.after_closing_texts(|this| this.update_tool(call_id, update, changed_files))
    }

    pub(crate) fn finish(&mut self, status: ActivityStatus) -> Vec<ActivityItemChange> {
        let mut changes = self.close_texts(status);
        for tool in &mut self.tools {
            if matches!(
                tool.status,
                ActivityStatus::Pending | ActivityStatus::Running
            ) {
                tool.status = status;
                changes.push(tool_change(tool));
            }
            drop_tool_sources(tool);
        }
        changes
    }

    pub(crate) fn finish_open_items(&mut self, status: ActivityStatus) -> Vec<ActivityItemChange> {
        let mut changes = self.finish(status);
        for plan in &mut self.plans {
            if matches!(
                plan.status,
                ActivityStatus::Pending | ActivityStatus::Running
            ) {
                plan.status = status;
                changes.push(plan_change(plan));
            }
        }
        changes
    }

    pub(crate) fn error_item(
        &mut self,
        tag: &str,
        message: &str,
        code: Option<String>,
    ) -> ActivityItemChange {
        let item_id = self.allocate_id();
        ActivityItemChange {
            item_id,
            kind: ActivityKind::Error,
            status: ActivityStatus::Failed,
            streaming: false,
            body: ActivityBody::Error {
                tag: tag.to_owned(),
                code,
                message: message.to_owned(),
            },
        }
    }

    fn allocate_id(&mut self) -> String {
        let id = format!("item-{}", self.next_item);
        self.next_item += 1;
        id
    }

    fn after_closing_texts(
        &mut self,
        change: impl FnOnce(&mut Self) -> Option<ActivityItemChange>,
    ) -> Vec<ActivityItemChange> {
        let mut out = self.close_texts(ActivityStatus::Completed);
        if let Some(change) = change(self) {
            out.push(change);
        }
        out
    }

    fn upsert_tool(
        &mut self,
        call_id: String,
        call: &ToolCall,
        changed_files: Vec<String>,
    ) -> Option<ActivityItemChange> {
        let index = self
            .tools
            .iter()
            .position(|tool| tool.tool_call_id == call_id);
        let item_id = self.tool_item_id(&call_id)?;
        let kind = tool_activity_kind(call.kind);
        let raw_output = call.raw_output.clone();
        let content = call.content.clone();
        let output =
            build_tool_output(kind == ActivityKind::Command, raw_output.as_ref(), &content);
        let previous_status = index.map(|index| self.tools[index].status);
        let mut tool = TrackedTool {
            item_id,
            tool_call_id: call_id,
            kind,
            status: tool_status(call.status),
            title: call.title.clone(),
            input_command: None,
            generic_input: None,
            command_input: None,
            input: None,
            raw_output,
            content,
            output,
            changed_files,
        };
        if let Some(input) = call.raw_input.as_ref() {
            record_tool_input(&mut tool, input);
        }
        refresh_tool_input(&mut tool, true);
        if previous_status.is_some_and(tool_is_open) && tool_ended(tool.status) {
            drop_tool_sources(&mut tool);
        }
        let change = tool_change(&tool);
        match index {
            Some(index) => self.tools[index] = tool,
            None => self.tools.push(tool),
        }
        Some(change)
    }

    fn update_tool(
        &mut self,
        call_id: String,
        update: &ToolCallUpdate,
        changed_files: Vec<String>,
    ) -> Option<ActivityItemChange> {
        let fields = &update.fields;
        if let Some(index) = self
            .tools
            .iter()
            .position(|tool| tool.tool_call_id == call_id)
        {
            let tool = &mut self.tools[index];
            let was_open = tool_is_open(tool.status);
            apply_tool_fields(tool, fields);
            if !changed_files.is_empty() {
                tool.changed_files = changed_files;
            }
            if was_open && tool_ended(tool.status) {
                drop_tool_sources(tool);
            }
            return Some(tool_change(tool));
        }
        let title = fields.title.clone()?;
        let item_id = self.tool_item_id(&call_id)?;
        let kind = fields
            .kind
            .map(tool_activity_kind)
            .unwrap_or(ActivityKind::OtherTool);
        let raw_output = fields.raw_output.clone();
        let content = fields.content.clone().unwrap_or_default();
        let output =
            build_tool_output(kind == ActivityKind::Command, raw_output.as_ref(), &content);
        let mut tool = TrackedTool {
            item_id,
            tool_call_id: call_id,
            kind,
            status: fields
                .status
                .map(tool_status)
                .unwrap_or(ActivityStatus::Pending),
            title,
            input_command: None,
            generic_input: None,
            command_input: None,
            input: None,
            raw_output,
            content,
            output,
            changed_files,
        };
        if let Some(input) = fields.raw_input.as_ref() {
            record_tool_input(&mut tool, input);
        }
        refresh_tool_input(&mut tool, true);
        if tool_ended(tool.status) {
            drop_tool_sources(&mut tool);
        }
        let change = tool_change(&tool);
        self.tools.push(tool);
        Some(change)
    }

    fn apply_plan_update(
        &mut self,
        update: &PlanUpdate,
        key: &str,
        raw_plan_all_closed: Option<bool>,
    ) -> Option<ActivityItemChange> {
        match &update.plan {
            PlanUpdateContent::Items(items) => {
                let steps = plan_steps(&items.entries);
                let status = plan_item_status(&items.entries, raw_plan_all_closed);
                Some(self.upsert_plan(
                    key,
                    ActivityKind::Plan,
                    ActivityBody::Plan { steps },
                    status,
                ))
            }
            PlanUpdateContent::Markdown(markdown) => {
                let path = markdown
                    .path
                    .as_ref()
                    .map(|path| path.display().to_string());
                Some(self.upsert_plan(
                    key,
                    ActivityKind::ProposedPlan,
                    ActivityBody::ProposedPlan {
                        text: markdown.content.clone(),
                        path,
                    },
                    ActivityStatus::Running,
                ))
            }
            _ => None,
        }
    }

    fn upsert_plan(
        &mut self,
        key: &str,
        kind: ActivityKind,
        body: ActivityBody,
        status: ActivityStatus,
    ) -> ActivityItemChange {
        if let Some(index) = self.plans.iter().position(|plan| plan.key == key) {
            let plan = &mut self.plans[index];
            plan.kind = kind;
            plan.status = status;
            plan.body = body;
            return plan_change(plan);
        }
        let plan = TrackedPlan {
            key: key.to_owned(),
            item_id: self.allocate_id(),
            kind,
            status,
            body,
        };
        let change = plan_change(&plan);
        self.plans.push(plan);
        change
    }

    fn remove_plan(&mut self, key: &str) -> Option<ActivityItemChange> {
        let index = self.plans.iter().position(|plan| plan.key == key)?;
        let plan = &mut self.plans[index];
        plan.status = ActivityStatus::Superseded;
        Some(plan_change(plan))
    }

    pub(crate) fn apply_changed_files(
        &mut self,
        call_id: &str,
        changed_files: Vec<String>,
    ) -> Option<ActivityItemChange> {
        let call_id = normalized_id(call_id)?;
        let tool = self
            .tools
            .iter_mut()
            .find(|tool| tool.tool_call_id == call_id)?;
        if tool.changed_files == changed_files {
            return None;
        }
        tool.changed_files = changed_files;
        Some(tool_change(tool))
    }
}

fn apply_tool_fields(
    tool: &mut TrackedTool,
    fields: &agent_client_protocol::v1::schema::ToolCallUpdateFields,
) {
    if let Some(kind) = fields.kind {
        tool.kind = tool_activity_kind(kind);
    }
    if let Some(title) = fields.title.as_ref() {
        tool.title = title.clone();
    }
    if let Some(status) = fields.status {
        tool.status = tool_status(status);
    }
    if let Some(input) = fields.raw_input.as_ref() {
        record_tool_input(tool, input);
    }
    if let Some(content) = fields.content.as_ref() {
        tool.content = content.clone();
    }
    if let Some(raw_output) = fields.raw_output.as_ref() {
        tool.raw_output = Some(raw_output.clone());
    }
    if fields.kind.is_some() || fields.title.is_some() || fields.raw_input.is_some() {
        let use_title = fields.kind.is_some() || fields.title.is_some();
        refresh_tool_input(tool, use_title);
    }
    if fields.kind.is_some() || fields.content.is_some() || fields.raw_output.is_some() {
        tool.output = build_tool_output(
            tool.kind == ActivityKind::Command,
            tool.raw_output.as_ref(),
            &tool.content,
        );
    }
}

fn record_tool_input(tool: &mut TrackedTool, input: &serde_json::Value) {
    tool.generic_input = Some(generic_input_text(input));
    if input_has_field(input) {
        tool.input_command = command_input_text(input);
    }
}

fn refresh_tool_input(tool: &mut TrackedTool, use_title: bool) {
    if tool.kind == ActivityKind::Command {
        let title = if use_title {
            Some(tool.title.as_str())
        } else {
            None
        };
        let input = build_tool_input(
            true,
            tool.input_command.as_deref(),
            None,
            title,
            tool.command_input.as_deref(),
        );
        tool.command_input = input.clone();
        tool.input = input;
    } else {
        tool.command_input = None;
        tool.input = build_tool_input(false, None, tool.generic_input.as_deref(), None, None);
    }
}

fn tool_is_open(status: ActivityStatus) -> bool {
    matches!(status, ActivityStatus::Pending | ActivityStatus::Running)
}

fn tool_ended(status: ActivityStatus) -> bool {
    matches!(
        status,
        ActivityStatus::Completed
            | ActivityStatus::Failed
            | ActivityStatus::Interrupted
            | ActivityStatus::Cancelled
    )
}

fn drop_tool_sources(tool: &mut TrackedTool) {
    if tool_ended(tool.status) {
        tool.raw_output = None;
        tool.content.clear();
    }
}

fn normalized_id(value: &str) -> Option<String> {
    let trimmed = trim_white_space(value);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

fn plan_update_id(update: &PlanUpdate) -> Option<String> {
    match &update.plan {
        PlanUpdateContent::Items(items) => Some(items.plan_id.to_string()),
        PlanUpdateContent::Markdown(markdown) => Some(markdown.plan_id.to_string()),
        _ => None,
    }
}

fn tool_change(tool: &TrackedTool) -> ActivityItemChange {
    ActivityItemChange {
        item_id: tool.item_id.clone(),
        kind: tool.kind,
        status: tool.status,
        streaming: false,
        body: ActivityBody::Tool {
            title: tool.title.clone(),
            input: tool.input.clone(),
            output: tool.output.clone(),
            changed_files: tool.changed_files.clone(),
        },
    }
}

fn plan_change(plan: &TrackedPlan) -> ActivityItemChange {
    ActivityItemChange {
        item_id: plan.item_id.clone(),
        kind: plan.kind,
        status: plan.status,
        streaming: false,
        body: plan.body.clone(),
    }
}

fn tool_activity_kind(kind: ToolKind) -> ActivityKind {
    match kind {
        ToolKind::Execute => ActivityKind::Command,
        ToolKind::Read => ActivityKind::FileRead,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => ActivityKind::FileChange,
        ToolKind::Search => ActivityKind::Search,
        ToolKind::Fetch => ActivityKind::WebSearch,
        _ => ActivityKind::OtherTool,
    }
}

fn tool_status(status: ToolCallStatus) -> ActivityStatus {
    match status {
        ToolCallStatus::Pending => ActivityStatus::Pending,
        ToolCallStatus::InProgress => ActivityStatus::Running,
        ToolCallStatus::Completed => ActivityStatus::Completed,
        ToolCallStatus::Failed => ActivityStatus::Failed,
        _ => ActivityStatus::Pending,
    }
}

fn plan_item_status(entries: &[PlanEntry], raw_plan_all_closed: Option<bool>) -> ActivityStatus {
    let all_closed = raw_plan_all_closed.unwrap_or_else(|| {
        !entries.is_empty()
            && entries
                .iter()
                .all(|entry| entry.status == PlanEntryStatus::Completed)
    });
    if all_closed {
        ActivityStatus::Completed
    } else {
        ActivityStatus::Running
    }
}

fn plan_steps(entries: &[PlanEntry]) -> Vec<PlanStep> {
    let mut steps: Vec<PlanStep> = Vec::new();
    for entry in entries {
        let state = match entry.status {
            PlanEntryStatus::Pending => PlanStepState::Pending,
            PlanEntryStatus::InProgress => PlanStepState::InProgress,
            PlanEntryStatus::Completed => PlanStepState::Completed,
            _ => continue,
        };
        let trimmed = trim_white_space(&entry.content);
        let text = if trimmed.is_empty() {
            format!("Step {}", steps.len() + 1)
        } else {
            trimmed.to_owned()
        };
        steps.push(PlanStep { text, state });
    }
    steps
}

#[cfg(test)]
mod tests {
    use agent_client_protocol::v1::schema::{
        Content, ContentBlock, ContentChunk, TextContent, ToolCallId, ToolCallUpdateFields,
    };

    use super::*;

    #[test]
    fn tool_sources_are_dropped_when_the_item_ends() {
        let mut mapper = ActivityMapper::new(1);
        let mut call = ToolCall::new("tool-1", "Run")
            .kind(ToolKind::Execute)
            .status(ToolCallStatus::InProgress);
        call.raw_output = Some(serde_json::json!("raw output"));
        call.content = vec![ToolCallContent::Content(Content::new(ContentBlock::Text(
            TextContent::new("entry"),
        )))];
        let _ = mapper.apply_update_with_changed_files(&SessionUpdate::ToolCall(call), Vec::new());
        assert!(mapper.tools[0].raw_output.is_some());
        assert!(!mapper.tools[0].content.is_empty());
        let update = ToolCallUpdate::new(
            ToolCallId::new("tool-1"),
            ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
        );
        let changes = mapper
            .apply_update_with_changed_files(&SessionUpdate::ToolCallUpdate(update), Vec::new());
        assert_eq!(changes.len(), 1);
        match &changes[0].body {
            ActivityBody::Tool {
                output: Some(output),
                ..
            } => assert_eq!(output, "raw output"),
            other => panic!("unexpected tool body: {other:?}"),
        }
        assert!(mapper.tools[0].raw_output.is_none());
        assert!(mapper.tools[0].content.is_empty());
    }

    #[test]
    // Owner note on the #431 review: 40,000 parts wait as new parts only.
    // Spec 05 B133 and B140: the driver gives the new part of a text.
    fn owner_431_driver_streams_40000_small_parts_without_full_text_copies() {
        let mut mapper = ActivityMapper::new(1);
        let mut queued = Vec::new();
        for _ in 0..40_000usize {
            let update = SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(
                TextContent::new("a"),
            )));
            queued.extend(mapper.apply_update_with_changed_files(&update, Vec::new()));
        }
        assert_eq!(queued.len(), 40_000);
        let queued_bytes: usize = queued
            .iter()
            .filter_map(|change| match &change.body {
                ActivityBody::TextPart { text } => Some(text.len()),
                _ => None,
            })
            .sum();
        assert_eq!(queued_bytes, 40_000);
        let finished = mapper.finish(ActivityStatus::Completed);
        assert_eq!(finished.len(), 1);
        assert!(matches!(
            &finished[0].body,
            ActivityBody::TextPart { text } if text.is_empty()
        ));
    }
}
