//! Approval request data and permission option selection.

use std::collections::{HashMap, HashSet};

use agent_client_protocol::v1::schema::{
    PermissionOption, PermissionOptionKind, RequestPermissionOutcome, RequestPermissionResponse,
    SelectedPermissionOutcome, ToolKind,
};

use crate::path_form::path_form_unknown;

/// Spec 05 Data: at most this many changed paths are readable.
pub const MAX_CHANGED_PATHS: usize = 256;
/// Spec 05 B201: with more marked tool calls, every call of the worker counts as marked.
const MAX_MARKED_CALLS: usize = 4_096;
/// Spec 05 B190 and B194: path fields of a tool call input.
const INPUT_PATH_FIELDS: [&str; 8] = [
    "path",
    "filePath",
    "file_path",
    "relativePath",
    "filename",
    "fileName",
    "newPath",
    "oldPath",
];
const COMMAND_FIELD: &str = "command";
const EXECUTABLE_FIELD: &str = "executable";
const ARGS_FIELD: &str = "args";

/// Kind of operation that needs approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalKind {
    Command,
    FileRead,
    FileChange,
}

/// Tool kind reported on an approval request for the policy rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    SwitchMode,
    Fetch,
    Other,
}

/// Changed paths of the tool call, or the fact that they are unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangedPaths {
    Known(Vec<String>),
    Unknown,
}

/// Pending approval request reported to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub request_id: String,
    pub kind: ApprovalKind,
    pub tool_kind: ApprovalToolKind,
    pub prompt: String,
    pub changed_paths: ChangedPaths,
    pub against_paths: ChangedPaths,
    pub readable_paths: Vec<String>,
    pub paths_unknown: bool,
}

/// Answer to a pending approval request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approve,
    Decline,
}

/// Answer of the engine without a person (spec 05 B110 and B111).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomaticAnswer {
    Allow,
    Deny,
}

pub(crate) fn kind_for_tool(tool_kind: ToolKind) -> ApprovalKind {
    match tool_kind {
        ToolKind::Read | ToolKind::Search | ToolKind::Fetch => ApprovalKind::FileRead,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move => ApprovalKind::FileChange,
        _ => ApprovalKind::Command,
    }
}

pub(crate) fn policy_tool_kind(tool_kind: ToolKind) -> ApprovalToolKind {
    match tool_kind {
        ToolKind::Read => ApprovalToolKind::Read,
        ToolKind::Edit => ApprovalToolKind::Edit,
        ToolKind::Delete => ApprovalToolKind::Delete,
        ToolKind::Move => ApprovalToolKind::Move,
        ToolKind::Search => ApprovalToolKind::Search,
        ToolKind::Execute => ApprovalToolKind::Execute,
        ToolKind::Think => ApprovalToolKind::Think,
        ToolKind::SwitchMode => ApprovalToolKind::SwitchMode,
        ToolKind::Fetch => ApprovalToolKind::Fetch,
        _ => ApprovalToolKind::Other,
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ChangedPathCollector {
    paths: Vec<String>,
    against: Vec<String>,
    unreadable: bool,
}

struct CollectedPaths {
    changed_paths: ChangedPaths,
    against_paths: ChangedPaths,
    readable_paths: Vec<String>,
    paths_unknown: bool,
}

#[derive(Clone, Copy)]
enum PathRole {
    Changed,
    Against,
}

impl ChangedPathCollector {
    pub(crate) fn record_changed(&mut self, path: &str) {
        self.push_path(path, PathRole::Changed);
    }

    pub(crate) fn record_input_value(&mut self, value: &serde_json::Value) {
        self.record_input_paths(value);
    }

    pub(crate) fn mark_unreadable(&mut self) {
        self.unreadable = true;
    }

    pub(crate) fn merge_from(&mut self, other: &ChangedPathCollector) {
        self.unreadable |= other.unreadable;
        for path in &other.paths {
            self.insert_path(path.clone(), PathRole::Changed);
        }
        for path in &other.against {
            self.insert_path(path.clone(), PathRole::Against);
        }
    }

    fn push_path(&mut self, path: &str, role: PathRole) {
        if path_form_unknown(path) {
            self.unreadable = true;
        }
        let display = path.replace('\0', "\u{FFFD}");
        self.insert_path(display, role);
    }

    fn insert_path(&mut self, path: String, role: PathRole) {
        let known = match role {
            PathRole::Changed => self.paths.contains(&path),
            PathRole::Against => self.against.contains(&path),
        };
        if known {
            return;
        }
        if self.paths.len() + self.against.len() >= MAX_CHANGED_PATHS {
            self.unreadable = true;
            return;
        }
        match role {
            PathRole::Changed => self.paths.push(path),
            PathRole::Against => self.against.push(path),
        }
    }

    fn record_input_paths(&mut self, value: &serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    if is_path_field(key) {
                        let role = if is_primary_input_field(key) {
                            PathRole::Changed
                        } else {
                            PathRole::Against
                        };
                        self.record_field_value(child, role);
                    } else {
                        self.record_deeper_input_paths(child);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    self.record_deeper_input_paths(item);
                }
            }
            _ => {}
        }
    }

    fn record_deeper_input_paths(&mut self, value: &serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    if is_path_field(key) {
                        self.record_field_value(child, PathRole::Against);
                    } else {
                        self.record_deeper_input_paths(child);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    self.record_deeper_input_paths(item);
                }
            }
            _ => {}
        }
    }

    fn record_field_value(&mut self, value: &serde_json::Value, role: PathRole) {
        match value {
            serde_json::Value::String(path) => {
                self.push_path(path, role);
            }
            serde_json::Value::Null => {}
            _ => {
                self.unreadable = true;
            }
        }
    }

    fn into_paths(self) -> CollectedPaths {
        let readable_paths = readable_union(&self.paths, &self.against);
        let paths_unknown = self.unreadable;
        if self.unreadable {
            return CollectedPaths {
                changed_paths: ChangedPaths::Unknown,
                against_paths: ChangedPaths::Unknown,
                readable_paths,
                paths_unknown,
            };
        }
        let changed_paths = if self.paths.is_empty() || self.paths.len() > MAX_CHANGED_PATHS {
            ChangedPaths::Unknown
        } else {
            ChangedPaths::Known(self.paths)
        };
        let against_paths = if self.against.len() > MAX_CHANGED_PATHS {
            ChangedPaths::Unknown
        } else {
            ChangedPaths::Known(self.against)
        };
        CollectedPaths {
            changed_paths,
            against_paths,
            readable_paths,
            paths_unknown,
        }
    }
}

fn readable_union(paths: &[String], against: &[String]) -> Vec<String> {
    let mut readable = Vec::with_capacity(paths.len() + against.len());
    for path in paths.iter().chain(against) {
        if !readable.iter().any(|existing| existing == path) {
            readable.push(path.clone());
        }
    }
    readable
}

#[cfg(test)]
impl ChangedPathCollector {
    fn record_update(&mut self, update: &agent_client_protocol::v1::schema::ToolCallUpdate) {
        let fields = &update.fields;
        for location in fields.locations.as_deref().unwrap_or(&[]) {
            let Some(path) = location.path.to_str() else {
                self.unreadable = true;
                continue;
            };
            self.record_changed(path);
        }
        for item in fields.content.as_deref().unwrap_or(&[]) {
            match item {
                agent_client_protocol::v1::schema::ToolCallContent::Diff(diff) => {
                    let Some(path) = diff.path.to_str() else {
                        self.unreadable = true;
                        continue;
                    };
                    self.record_changed(path);
                }
                agent_client_protocol::v1::schema::ToolCallContent::Content(_) => {}
                _ => self.unreadable = true,
            }
        }
        if let Some(input) = fields.raw_input.as_ref() {
            self.record_input_value(input);
        }
    }
}

fn is_path_field(key: &str) -> bool {
    INPUT_PATH_FIELDS.contains(&key)
}

fn is_primary_input_field(key: &str) -> bool {
    matches!(key, "path" | "filePath" | "file_path")
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ToolCallData {
    paths: ChangedPathCollector,
    title: Option<String>,
    title_clear: bool,
    kind: Option<ToolKind>,
    kind_clear: bool,
    kind_other_on_damage: bool,
    has_input: bool,
    command_text: Option<String>,
}

impl ToolCallData {
    pub(crate) fn record_title(&mut self, title: &str) {
        if !title.is_empty() {
            self.title = Some(title.to_owned());
            self.title_clear = false;
        }
    }

    pub(crate) fn clear_title(&mut self) {
        self.title = None;
        self.title_clear = true;
    }

    pub(crate) fn record_kind(&mut self, kind: ToolKind) {
        self.kind = Some(kind);
        self.kind_clear = false;
    }

    pub(crate) fn clear_kind(&mut self) {
        self.kind = None;
        self.kind_clear = true;
    }

    pub(crate) fn record_unknown_kind_damaged(&mut self) {
        self.kind = Some(ToolKind::Other);
        self.kind_clear = false;
        self.kind_other_on_damage = true;
    }

    pub(crate) fn record_input(&mut self, input: &serde_json::Value) {
        if input_has_field(input) {
            self.has_input = true;
            self.command_text = command_text_from_input(input);
        }
        self.paths.record_input_value(input);
    }

    pub(crate) fn record_changed_path(&mut self, path: &str) {
        self.paths.record_changed(path);
    }

    pub(crate) fn mark_unreadable(&mut self) {
        self.paths.mark_unreadable();
    }

    pub(crate) fn merge_request(&mut self, overlay: &ToolCallData) {
        self.paths.merge_from(&overlay.paths);
        if overlay.kind_clear {
            self.kind = None;
            self.kind_clear = true;
        } else if overlay.kind.is_some() {
            self.kind = overlay.kind;
            self.kind_clear = false;
        }
        if let Some(title) = &overlay.title {
            self.title = Some(title.clone());
            self.title_clear = false;
        } else if overlay.title_clear {
            self.title = None;
            self.title_clear = true;
        }
        if overlay.has_input {
            self.has_input = true;
            self.command_text = overlay.command_text.clone();
        }
    }

    pub(crate) fn apply_valid(&mut self, other: ToolCallData) {
        self.merge_request(&other);
    }

    pub(crate) fn apply_damaged(&mut self, overlay: &ToolCallData) {
        self.paths.mark_unreadable();
        if overlay.kind_other_on_damage {
            self.kind = Some(ToolKind::Other);
            self.kind_clear = false;
        }
    }
}

fn input_has_field(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Object(map) => !map.is_empty(),
        serde_json::Value::Array(items) => !items.is_empty(),
        _ => true,
    }
}

#[derive(Default)]
pub(crate) struct ToolPathTracker {
    calls: HashMap<String, ToolCallData>,
    pending_request: Option<(ToolCallData, bool)>,
    marks: CallMarks,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CallMarks {
    ids: HashSet<String>,
    all: bool,
}

impl CallMarks {
    pub(crate) fn add(&mut self, id: &str) {
        if self.all || self.ids.contains(id) {
            return;
        }
        if self.ids.len() >= MAX_MARKED_CALLS {
            self.all = true;
            self.ids.clear();
            return;
        }
        self.ids.insert(id.to_owned());
    }

    pub(crate) fn merge(&mut self, other: &CallMarks) {
        if other.all {
            self.all = true;
            self.ids.clear();
            return;
        }
        for id in &other.ids {
            self.add(id);
        }
    }

    fn contains(&self, id: &str) -> bool {
        self.all || self.ids.contains(id)
    }
}

impl ToolPathTracker {
    pub(crate) fn with_marks(marks: CallMarks) -> Self {
        Self {
            marks,
            ..Self::default()
        }
    }

    pub(crate) fn marks(&self) -> &CallMarks {
        &self.marks
    }

    pub(crate) fn add_mark(&mut self, id: &str) {
        self.marks.add(id);
    }

    pub(crate) fn call_mut(&mut self, id: &str) -> &mut ToolCallData {
        self.calls.entry(id.to_owned()).or_default()
    }

    pub(crate) fn mark_call_unknown(&mut self, id: &str) {
        self.call_mut(id).mark_unreadable();
        self.marks.add(id);
    }

    pub(crate) fn mark_all_unknown(&mut self) {
        let ids: Vec<String> = self.calls.keys().cloned().collect();
        for id in ids {
            self.mark_call_unknown(&id);
        }
    }

    pub(crate) fn set_pending_request(&mut self, request: Option<ToolCallData>, damaged: bool) {
        self.pending_request = request.map(|call| (call, damaged));
    }

    pub(crate) fn clear_pending_request(&mut self) {
        self.pending_request = None;
    }

    pub(crate) fn approval_request(&self, request_id: String, call_id: &str) -> ApprovalRequest {
        let mut call = self.calls.get(call_id).cloned().unwrap_or_default();
        if let Some((overlay, damaged)) = &self.pending_request {
            if *damaged {
                call.mark_unreadable();
            }
            call.merge_request(overlay);
        }
        if self.marks.contains(call_id) {
            call.paths.mark_unreadable();
        }
        let tool_kind = call.kind.unwrap_or(ToolKind::Other);
        let kind = kind_for_tool(tool_kind);
        let command_text = call
            .command_text
            .clone()
            .or_else(|| title_command_text(tool_kind, call.title.as_deref()));
        let paths = call.paths.into_paths();
        let prompt = approval_prompt(
            kind,
            command_text.as_deref(),
            call.title.as_deref(),
            &paths.readable_paths,
            call_id,
        );
        ApprovalRequest {
            request_id,
            kind,
            tool_kind: policy_tool_kind(tool_kind),
            prompt,
            changed_paths: paths.changed_paths,
            against_paths: paths.against_paths,
            readable_paths: paths.readable_paths,
            paths_unknown: paths.paths_unknown,
        }
    }
}

fn command_text_from_input(input: &serde_json::Value) -> Option<String> {
    let fields = input.as_object()?;
    if let Some(command) = fields.get(COMMAND_FIELD).and_then(text_or_text_list) {
        return Some(command);
    }
    let executable = fields
        .get(EXECUTABLE_FIELD)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())?;
    let mut command = executable.to_owned();
    if let Some(args) = fields.get(ARGS_FIELD).and_then(text_or_text_list) {
        command.push(' ');
        command.push_str(&args);
    }
    Some(command)
}

fn text_or_text_list(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => text_entry(text),
        serde_json::Value::Array(items) => {
            let parts: Vec<&str> = items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .filter(|text| !is_blank(text))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(" "))
            }
        }
        _ => None,
    }
}

fn text_entry(text: &str) -> Option<String> {
    if is_blank(text) {
        None
    } else {
        Some(text.to_owned())
    }
}

fn is_blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn title_command_text(tool_kind: ToolKind, title: Option<&str>) -> Option<String> {
    if tool_kind != ToolKind::Execute {
        return None;
    }
    let title = title?;
    let start = title.find('`')?;
    let after_start = &title[start + 1..];
    let end = after_start.find('`')?;
    let part = &after_start[..end];
    if is_blank(part) {
        None
    } else {
        Some(part.to_owned())
    }
}

fn approval_prompt(
    kind: ApprovalKind,
    command_text: Option<&str>,
    title: Option<&str>,
    readable_paths: &[String],
    call_id: &str,
) -> String {
    match kind {
        ApprovalKind::FileChange => file_change_prompt(readable_paths, command_text, call_id),
        ApprovalKind::Command => command_text
            .or(title)
            .map(str::to_owned)
            .unwrap_or_else(|| call_id.to_owned()),
        ApprovalKind::FileRead => title
            .map(str::to_owned)
            .unwrap_or_else(|| call_id.to_owned()),
    }
}

fn file_change_prompt(
    readable_paths: &[String],
    command_text: Option<&str>,
    call_id: &str,
) -> String {
    let mut lines: Vec<String> = readable_paths.to_vec();
    if let Some(command) = command_text {
        lines.push(command.to_owned());
    }
    if lines.is_empty() {
        call_id.to_owned()
    } else {
        lines.join("\n")
    }
}

pub(crate) fn response_for(
    decision: ApprovalDecision,
    options: &[PermissionOption],
) -> RequestPermissionResponse {
    let wanted = match decision {
        ApprovalDecision::Approve => PermissionOptionKind::AllowOnce,
        ApprovalDecision::Decline => PermissionOptionKind::RejectOnce,
    };
    let selected = options.iter().find(|option| option.kind == wanted);
    let outcome = match selected {
        Some(option) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
            option.option_id.clone(),
        )),
        None => RequestPermissionOutcome::Cancelled,
    };
    RequestPermissionResponse::new(outcome)
}

pub(crate) fn response_for_automatic(
    answer: AutomaticAnswer,
    options: &[PermissionOption],
) -> RequestPermissionResponse {
    let wanted: &[PermissionOptionKind] = match answer {
        // Spec 05 B110: allow once, then allow always, then cancelled.
        AutomaticAnswer::Allow => &[
            PermissionOptionKind::AllowOnce,
            PermissionOptionKind::AllowAlways,
        ],
        // Spec 05 B111: reject once, then cancelled.
        AutomaticAnswer::Deny => &[PermissionOptionKind::RejectOnce],
    };
    let selected = wanted
        .iter()
        .find_map(|kind| options.iter().find(|option| option.kind == *kind));
    let outcome = match selected {
        Some(option) => RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
            option.option_id.clone(),
        )),
        None => RequestPermissionOutcome::Cancelled,
    };
    RequestPermissionResponse::new(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_client_protocol::v1::schema::{
        Diff, ToolCallContent, ToolCallId, ToolCallLocation, ToolCallUpdate, ToolCallUpdateFields,
    };
    use std::path::PathBuf;

    fn changed_paths_for_update(update: &ToolCallUpdate) -> ChangedPaths {
        let mut collector = ChangedPathCollector::default();
        collector.record_update(update);
        collector.into_paths().changed_paths
    }

    fn update_with_locations(paths: Vec<String>) -> ToolCallUpdate {
        let locations = paths
            .into_iter()
            .map(|path| ToolCallLocation::new(PathBuf::from(path)))
            .collect::<Vec<_>>();
        ToolCallUpdate::new(
            ToolCallId::new("tool-1"),
            ToolCallUpdateFields::new().locations(locations),
        )
    }

    #[test]
    fn changed_paths_keep_up_to_256_absolute_paths() {
        let paths: Vec<String> = (0..MAX_CHANGED_PATHS)
            .map(|index| {
                std::env::temp_dir()
                    .join(format!("file-{index}.txt"))
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            changed_paths_for_update(&update_with_locations(paths.clone())),
            ChangedPaths::Known(paths)
        );
    }

    #[test]
    fn changed_paths_unknown_above_the_limit_or_missing() {
        let too_many: Vec<String> = (0..=MAX_CHANGED_PATHS)
            .map(|index| {
                std::env::temp_dir()
                    .join(format!("file-{index}.txt"))
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            changed_paths_for_update(&update_with_locations(too_many)),
            ChangedPaths::Unknown
        );
        assert_eq!(
            changed_paths_for_update(&update_with_locations(Vec::new())),
            ChangedPaths::Unknown
        );
        let no_locations = ToolCallUpdate::new(
            ToolCallId::new("tool-1"),
            ToolCallUpdateFields::new().title("Edit"),
        );
        assert_eq!(
            changed_paths_for_update(&no_locations),
            ChangedPaths::Unknown
        );
    }

    #[test]
    fn changed_paths_keep_relative_paths() {
        let update = update_with_locations(vec!["src/lib.rs".to_owned()]);
        assert_eq!(
            changed_paths_for_update(&update),
            ChangedPaths::Known(vec!["src/lib.rs".to_owned()])
        );
    }

    #[test]
    fn changed_paths_include_diff_paths_and_input_path_fields() {
        let inside = std::env::temp_dir()
            .join("workspace")
            .join("inside.txt")
            .to_string_lossy()
            .into_owned();
        let diff_path = std::env::temp_dir()
            .join("outside")
            .join("diff.txt")
            .to_string_lossy()
            .into_owned();
        let input_path = std::env::temp_dir()
            .join("outside")
            .join("input.txt")
            .to_string_lossy()
            .into_owned();
        let update = ToolCallUpdate::new(
            ToolCallId::new("tool-1"),
            ToolCallUpdateFields::new()
                .locations(vec![ToolCallLocation::new(inside.as_str())])
                .content(vec![ToolCallContent::Diff(Diff::new(
                    diff_path.as_str(),
                    "new text",
                ))])
                .raw_input(serde_json::json!({ "file_path": input_path })),
        );
        match changed_paths_for_update(&update) {
            ChangedPaths::Known(paths) => {
                assert!(paths.contains(&inside));
                assert!(paths.contains(&diff_path));
                assert!(paths.contains(&input_path));
            }
            ChangedPaths::Unknown => panic!("changed paths must be known"),
        }
    }
}
