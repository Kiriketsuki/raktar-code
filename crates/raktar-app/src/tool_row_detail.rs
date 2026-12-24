//! Lazy detail text and its cache for tool and plan rows of spec 11 B17, B63, B66 and B67.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::control_pictures::control_pictures;
use crate::plan_row::plan_detail;
use crate::route_view::ItemOverrides;
use crate::timeline_rows::TimelineRow;
use crate::tool_row_texts as texts;
use crate::tool_rows::ToolRowKind;

pub const MAX_DETAIL_BYTES: usize = 262_144;
const BODY_FIELD: &str = "body";
const INPUT_FIELD: &str = "input";
const OUTPUT_FIELD: &str = "output";
const TEXT_FIELD: &str = "text";
const ITEM_ID_FIELD: &str = "item_id";
const CHANGED_FILES_FIELD: &str = "changed_files";

/// One labelled block of a detail. The view draws each block and the height counts it.
#[derive(Clone, PartialEq, Eq)]
pub struct DetailSection {
    pub label: Option<Arc<str>>,
    pub text: Arc<str>,
    pub code: bool,
}

// The text comes from an agent, so the debug form leaves it out.
impl fmt::Debug for DetailSection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DetailSection")
            .field("bytes", &self.text.len())
            .field("code", &self.code)
            .finish()
    }
}

pub(crate) type ToolDetail = Arc<[DetailSection]>;

pub(crate) fn build_detail(item: &Value, kind: ToolRowKind) -> Option<ToolDetail> {
    let body = item.get(BODY_FIELD)?;
    let sections = match kind {
        ToolRowKind::Reasoning => text_field(body, TEXT_FIELD)
            .filter(|text| !text.is_empty())
            .map(|text| vec![unlabelled(text.to_string())]),
        ToolRowKind::Plan => plan_detail(item).map(|text| vec![unlabelled(text)]),
        ToolRowKind::Command
        | ToolRowKind::FileRead
        | ToolRowKind::FileChange
        | ToolRowKind::Search
        | ToolRowKind::WebSearch
        | ToolRowKind::OtherTool => Some(tool_sections(body, kind)),
        _ => None,
    }
    .filter(|sections| !sections.is_empty())?;
    let bytes: usize = sections.iter().map(|section| section.text.len()).sum();
    crate::timeline_rows::note_text_copy(bytes);
    Some(Arc::from(sections))
}

fn unlabelled(text: String) -> DetailSection {
    DetailSection {
        label: None,
        text: Arc::from(text),
        code: false,
    }
}

fn labelled(label: &str, text: String, code: bool) -> DetailSection {
    DetailSection {
        label: Some(Arc::from(format!("{label}:"))),
        text: Arc::from(text),
        code,
    }
}

fn tool_sections(body: &Value, kind: ToolRowKind) -> Vec<DetailSection> {
    let input = text_field(body, INPUT_FIELD).filter(|text| !text.is_empty());
    let output = text_field(body, OUTPUT_FIELD).filter(|text| !text.is_empty());
    let code = matches!(kind, ToolRowKind::Command | ToolRowKind::FileChange);
    let mut sections = Vec::new();
    if let Some(input) = input {
        let limited = limit_utf8(input, MAX_DETAIL_BYTES);
        let shown = if kind == ToolRowKind::Command {
            control_pictures(&limited)
        } else {
            limited
        };
        sections.push(labelled(texts::DETAIL_INPUT_LABEL, shown, code));
    }
    if let Some(output) = output {
        let limited = limit_utf8(output, MAX_DETAIL_BYTES);
        sections.push(labelled(texts::DETAIL_OUTPUT_LABEL, limited, code));
    }
    if kind == ToolRowKind::FileChange {
        sections.extend(changed_files_section(body));
    }
    sections
}

fn changed_files_section(body: &Value) -> Option<DetailSection> {
    let paths: Vec<String> = body
        .get(CHANGED_FILES_FIELD)
        .and_then(Value::as_array)?
        .iter()
        .filter_map(Value::as_str)
        .map(control_pictures)
        .collect();
    if paths.is_empty() {
        return None;
    }
    let shown = limit_utf8(&paths.join("\n"), MAX_DETAIL_BYTES);
    Some(labelled(texts::DETAIL_CHANGED_FILES_LABEL, shown, false))
}

/// Height of the drawn detail. `measure` gets each text and whether it uses the code font.
pub(crate) fn detail_height(
    sections: &[DetailSection],
    gap: f32,
    mut measure: impl FnMut(&str, bool) -> f32,
) -> f32 {
    let parts: f32 = sections
        .iter()
        .map(|section| {
            let label = section
                .label
                .as_deref()
                .map_or(0.0, |label| measure(label, false));
            label + measure(&section.text, section.code)
        })
        .sum();
    parts + gap * sections.len().saturating_sub(1) as f32
}

#[cfg(test)]
pub(crate) fn plain_text(sections: &[DetailSection]) -> String {
    let blocks: Vec<String> = sections
        .iter()
        .map(|section| match &section.label {
            Some(label) => format!("{label}\n{}", section.text),
            None => section.text.to_string(),
        })
        .collect();
    blocks.join("\n\n")
}

pub(crate) fn limit_utf8(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let marker = texts::CUT_MARKER;
    if limit <= marker.len() {
        return prefix_bytes(text, limit).to_string();
    }
    let mut shown = prefix_bytes(text, limit - marker.len()).to_string();
    shown.push_str(marker);
    shown
}

fn prefix_bytes(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    text.get(..end).unwrap_or("")
}

#[derive(Debug, Clone)]
struct CachedDetail {
    source: usize,
    content: ToolDetail,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ToolDetailCache {
    entries: HashMap<String, CachedDetail>,
}

impl ToolDetailCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn detail(&self, item_id: &str) -> Option<&ToolDetail> {
        self.entries.get(item_id).map(|entry| &entry.content)
    }
}

pub(crate) fn sync_tool_details(
    open_rows: &mut BTreeSet<String>,
    cache: &mut ToolDetailCache,
    rows: &[TimelineRow],
    items: &[Value],
    overrides: Option<&ItemOverrides>,
    content_tag: usize,
    content_ready: bool,
) {
    if !content_ready {
        return;
    }
    let mut next_open = BTreeSet::new();
    let mut next_entries = HashMap::new();
    for row in rows {
        let TimelineRow::Tool(tool) = row else {
            continue;
        };
        if !tool.has_detail || !open_rows.contains(&tool.item_id) {
            continue;
        }
        let Some((item, source)) = item_source(&tool.item_id, items, overrides, content_tag) else {
            continue;
        };
        if let Some(cached) = cache.entries.get(&tool.item_id)
            && cached.source == source
        {
            next_open.insert(tool.item_id.clone());
            next_entries.insert(tool.item_id.clone(), cached.clone());
            continue;
        }
        if let Some(content) = build_detail(item, tool.kind) {
            next_open.insert(tool.item_id.clone());
            next_entries.insert(tool.item_id.clone(), CachedDetail { source, content });
        }
    }
    *open_rows = next_open;
    *cache = ToolDetailCache {
        entries: next_entries,
    };
}

fn item_source<'a>(
    item_id: &str,
    items: &'a [Value],
    overrides: Option<&'a ItemOverrides>,
    content_tag: usize,
) -> Option<(&'a Value, usize)> {
    if let Some(entry) = overrides.and_then(|overrides| overrides.get_entry(item_id)) {
        return Some((&entry.item, Arc::as_ptr(entry) as usize));
    }
    items
        .iter()
        .find(|item| text_field(item, ITEM_ID_FIELD) == Some(item_id))
        .map(|item| (item, content_tag))
}

fn text_field<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field).and_then(Value::as_str)
}
