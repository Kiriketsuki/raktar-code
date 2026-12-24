//! Lazy detail text and its cache for tool and plan rows of spec 11 B17, B63, B66 and B67.

use std::collections::{BTreeSet, HashMap};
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailPart {
    pub text: String,
    pub code: bool,
}

pub(crate) fn build_detail(item: &Value, kind: ToolRowKind) -> Option<Arc<str>> {
    let body = item.get(BODY_FIELD)?;
    let text = match kind {
        ToolRowKind::Reasoning => text_field(body, TEXT_FIELD)
            .filter(|text| !text.is_empty())
            .map(str::to_string),
        ToolRowKind::Plan => plan_detail(item),
        ToolRowKind::Command
        | ToolRowKind::FileRead
        | ToolRowKind::FileChange
        | ToolRowKind::Search
        | ToolRowKind::WebSearch
        | ToolRowKind::OtherTool => tool_detail_text(body, kind),
        _ => None,
    }?;
    crate::timeline_rows::note_text_copy(text.len());
    Some(Arc::from(text))
}

fn tool_detail_text(body: &Value, kind: ToolRowKind) -> Option<String> {
    let input = text_field(body, INPUT_FIELD).filter(|text| !text.is_empty());
    let output = text_field(body, OUTPUT_FIELD).filter(|text| !text.is_empty());
    let mut parts = Vec::new();
    if let Some(input) = input {
        let limited = limit_utf8(input, MAX_DETAIL_BYTES);
        let shown = if kind == ToolRowKind::Command {
            control_pictures(&limited)
        } else {
            limited
        };
        parts.push(format!("{}:\n{}", texts::DETAIL_INPUT_LABEL, shown));
    }
    if let Some(output) = output {
        let limited = limit_utf8(output, MAX_DETAIL_BYTES);
        parts.push(format!("{}:\n{}", texts::DETAIL_OUTPUT_LABEL, limited));
    }
    if kind == ToolRowKind::FileChange
        && let Some(files) = body.get(CHANGED_FILES_FIELD).and_then(Value::as_array)
    {
        let paths: Vec<String> = files
            .iter()
            .filter_map(Value::as_str)
            .map(control_pictures)
            .collect();
        if !paths.is_empty() {
            let shown = limit_utf8(&paths.join("\n"), MAX_DETAIL_BYTES);
            parts.push(format!("{}:\n{}", texts::DETAIL_CHANGED_FILES_LABEL, shown));
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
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
    text: Arc<str>,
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

    pub(crate) fn detail(&self, item_id: &str) -> Option<&Arc<str>> {
        self.entries.get(item_id).map(|entry| &entry.text)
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
        if let Some(text) = build_detail(item, tool.kind) {
            next_open.insert(tool.item_id.clone());
            next_entries.insert(tool.item_id.clone(), CachedDetail { source, text });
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

pub fn detail_parts(detail: &str, kind: ToolRowKind) -> Vec<DetailPart> {
    if !matches!(kind, ToolRowKind::Command | ToolRowKind::FileChange) {
        return vec![DetailPart {
            text: detail.to_string(),
            code: false,
        }];
    }
    let input_label = format!("{}:", texts::DETAIL_INPUT_LABEL);
    let output_label = format!("{}:", texts::DETAIL_OUTPUT_LABEL);
    let mut parts: Vec<DetailPart> = Vec::new();
    for (index, section) in detail.split("\n\n").enumerate() {
        if index > 0 {
            parts.push(DetailPart {
                text: "\n\n".to_string(),
                code: false,
            });
        }
        let Some((label, content)) = section.split_once('\n') else {
            parts.push(DetailPart {
                text: section.to_string(),
                code: false,
            });
            continue;
        };
        let is_code = label == input_label || label == output_label;
        if is_code {
            parts.push(DetailPart {
                text: format!("{label}\n"),
                code: false,
            });
            parts.push(DetailPart {
                text: content.to_string(),
                code: true,
            });
        } else {
            parts.push(DetailPart {
                text: section.to_string(),
                code: false,
            });
        }
    }
    parts
}
