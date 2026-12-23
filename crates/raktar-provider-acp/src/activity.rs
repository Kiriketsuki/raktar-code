//! Plain activity item changes mapped from ACP session updates.

use agent_client_protocol::v1::schema::{
    ContentBlock, ContentChunk, PlanEntry, PlanEntryStatus, PlanUpdate, PlanUpdateContent,
    SessionUpdate, ToolCall, ToolCallContent, ToolCallStatus, ToolCallUpdate, ToolKind,
};

use crate::content::render_content_block;
use crate::limits::{MAX_MESSAGE_CHUNK_CODE_UNITS, cut_utf16, trim_white_space};
use crate::tool_output::{build_tool_input, build_tool_output};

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
    Tool {
        title: String,
        input: Option<String>,
        output: Option<String>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextSource {
    AgentMessage,
    UserMessage,
    Reasoning,
}

#[derive(Debug, Clone)]
struct OpenText {
    item_id: String,
    kind: ActivityKind,
    source: TextSource,
    message_id: Option<String>,
    text: String,
}

#[derive(Debug, Clone)]
struct TrackedTool {
    item_id: String,
    tool_call_id: String,
    kind: ActivityKind,
    status: ActivityStatus,
    title: String,
    input: Option<String>,
    raw_output: Option<serde_json::Value>,
    content: Vec<ToolCallContent>,
    output: Option<String>,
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
    plans: Vec<TrackedPlan>,
}

impl ActivityMapper {
    pub(crate) fn new(next_item: u64) -> Self {
        Self {
            next_item,
            open_texts: Vec::new(),
            tools: Vec::new(),
            plans: Vec::new(),
        }
    }

    pub(crate) fn apply_update(&mut self, update: &SessionUpdate) -> Vec<ActivityItemChange> {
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
            SessionUpdate::ToolCall(call) => {
                let Some(call_id) = normalized_id(&call.tool_call_id.to_string()) else {
                    return Vec::new();
                };
                self.after_closing_texts(|this| this.upsert_tool(call_id, call))
            }
            SessionUpdate::ToolCallUpdate(update) => {
                let Some(call_id) = normalized_id(&update.tool_call_id.to_string()) else {
                    return Vec::new();
                };
                self.after_closing_texts(|this| this.update_tool(call_id, update))
            }
            SessionUpdate::Plan(plan) => {
                let steps = plan_steps(&plan.entries);
                self.after_closing_texts(|this| {
                    Some(this.upsert_plan(
                        LEGACY_PLAN_KEY,
                        ActivityKind::Plan,
                        ActivityBody::Plan { steps },
                        ActivityStatus::Running,
                    ))
                })
            }
            SessionUpdate::PlanUpdate(update) => {
                let Some(plan_id) = plan_update_id(update) else {
                    return Vec::new();
                };
                let Some(plan_id) = normalized_id(&plan_id) else {
                    return Vec::new();
                };
                self.after_closing_texts(|this| this.apply_plan_update(update, &plan_id))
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

    fn text_chunk(&mut self, source: TextSource, chunk: &ContentChunk) -> Vec<ActivityItemChange> {
        let text = match source {
            TextSource::AgentMessage => {
                let rendered = render_content_block(&chunk.content);
                let cut = cut_utf16(&rendered, MAX_MESSAGE_CHUNK_CODE_UNITS);
                if cut.is_empty() {
                    return Vec::new();
                }
                cut.to_owned()
            }
            TextSource::Reasoning | TextSource::UserMessage => {
                let Some(text) = text_content(&chunk.content) else {
                    return Vec::new();
                };
                if source == TextSource::Reasoning && text.is_empty() {
                    return Vec::new();
                }
                text.to_owned()
            }
        };
        let mut out = self.close_other_texts(source);
        let message_id = chunk.message_id.as_ref().map(|id| id.to_string());
        if let Some(index) = self
            .open_texts
            .iter()
            .position(|open| open.source == source)
        {
            if same_message(&self.open_texts[index].message_id, &message_id) {
                let open = &mut self.open_texts[index];
                open.text.push_str(&text);
                out.push(text_change(open, ActivityStatus::Running, true));
                return out;
            }
            let closed = self.open_texts.remove(index);
            out.push(text_change(&closed, ActivityStatus::Completed, false));
        }
        let kind = match source {
            TextSource::Reasoning => ActivityKind::Reasoning,
            _ => ActivityKind::Message,
        };
        let open = OpenText {
            item_id: self.allocate_id(),
            kind,
            source,
            message_id,
            text,
        };
        out.push(text_change(&open, ActivityStatus::Running, true));
        self.open_texts.push(open);
        out
    }

    fn close_other_texts(&mut self, keep: TextSource) -> Vec<ActivityItemChange> {
        let open_texts = std::mem::take(&mut self.open_texts);
        let mut changes = Vec::new();
        for open in open_texts {
            if open.source == keep {
                self.open_texts.push(open);
            } else {
                changes.push(text_change(&open, ActivityStatus::Completed, false));
            }
        }
        changes
    }

    fn close_texts(&mut self, status: ActivityStatus) -> Vec<ActivityItemChange> {
        std::mem::take(&mut self.open_texts)
            .iter()
            .map(|open| text_change(open, status, false))
            .collect()
    }

    fn upsert_tool(&mut self, call_id: String, call: &ToolCall) -> Option<ActivityItemChange> {
        let index = self
            .tools
            .iter()
            .position(|tool| tool.tool_call_id == call_id);
        let item_id = match index {
            Some(index) => self.tools[index].item_id.clone(),
            None => self.allocate_id(),
        };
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
            input: call.raw_input.as_ref().map(build_tool_input),
            raw_output,
            content,
            output,
        };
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
            if was_open && tool_ended(tool.status) {
                drop_tool_sources(tool);
            }
            return Some(tool_change(tool));
        }
        let title = fields.title.clone()?;
        let kind = fields
            .kind
            .map(tool_activity_kind)
            .unwrap_or(ActivityKind::OtherTool);
        let raw_output = fields.raw_output.clone();
        let content = fields.content.clone().unwrap_or_default();
        let output =
            build_tool_output(kind == ActivityKind::Command, raw_output.as_ref(), &content);
        let mut tool = TrackedTool {
            item_id: self.allocate_id(),
            tool_call_id: call_id,
            kind,
            status: fields
                .status
                .map(tool_status)
                .unwrap_or(ActivityStatus::Pending),
            title,
            input: fields.raw_input.as_ref().map(build_tool_input),
            raw_output,
            content,
            output,
        };
        if tool_ended(tool.status) {
            drop_tool_sources(&mut tool);
        }
        let change = tool_change(&tool);
        self.tools.push(tool);
        Some(change)
    }

    fn apply_plan_update(&mut self, update: &PlanUpdate, key: &str) -> Option<ActivityItemChange> {
        match &update.plan {
            PlanUpdateContent::Items(items) => {
                let steps = plan_steps(&items.entries);
                Some(self.upsert_plan(
                    key,
                    ActivityKind::Plan,
                    ActivityBody::Plan { steps },
                    ActivityStatus::Running,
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
        tool.input = Some(build_tool_input(input));
    }
    if let Some(content) = fields.content.as_ref() {
        tool.content = content.clone();
    }
    if let Some(raw_output) = fields.raw_output.as_ref() {
        tool.raw_output = Some(raw_output.clone());
    }
    if fields.kind.is_some() || fields.content.is_some() || fields.raw_output.is_some() {
        tool.output = build_tool_output(
            tool.kind == ActivityKind::Command,
            tool.raw_output.as_ref(),
            &tool.content,
        );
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

fn text_content(content: &ContentBlock) -> Option<&str> {
    match content {
        ContentBlock::Text(text) => Some(&text.text),
        _ => None,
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

fn same_message(left: &Option<String>, right: &Option<String>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left == right,
        _ => true,
    }
}

fn text_change(open: &OpenText, status: ActivityStatus, streaming: bool) -> ActivityItemChange {
    ActivityItemChange {
        item_id: open.item_id.clone(),
        kind: open.kind,
        status,
        streaming,
        body: ActivityBody::Text {
            text: open.text.clone(),
        },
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
        Content, TextContent, ToolCallId, ToolCallUpdateFields,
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
        let _ = mapper.apply_update(&SessionUpdate::ToolCall(call));
        assert!(mapper.tools[0].raw_output.is_some());
        assert!(!mapper.tools[0].content.is_empty());
        let update = ToolCallUpdate::new(
            ToolCallId::new("tool-1"),
            ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
        );
        let changes = mapper.apply_update(&SessionUpdate::ToolCallUpdate(update));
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
}
