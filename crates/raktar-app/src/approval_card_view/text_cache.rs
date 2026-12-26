//! Approval card display formatting and per-slot text measurement cache.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{Font, FontStyle, FontWeight, HighlightStyle, SharedString, StyledText, Window, rgb};

use crate::approval_scroll::{REASON_INNER_MAX_HEIGHT, approval_text_overflows};
use crate::approval_text::{ApprovalText, ApprovalTextPart};
use crate::approval_texts;
use crate::approval_view::ApprovalCopyCounter;
use crate::theme::{TIMELINE_APPROVAL_TEXT_MAX_HEIGHT, Theme};

#[derive(Clone)]
pub(crate) struct ApprovalDisplay {
    pub text: Arc<str>,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
}

impl Default for ApprovalDisplay {
    fn default() -> Self {
        Self {
            text: Arc::from(""),
            highlights: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum TextSlot {
    Detail,
    Reason,
}

pub(crate) struct CachedApprovalText {
    pub parsed: Arc<ApprovalText>,
    pub display: ApprovalDisplay,
    pub overflows: bool,
}

struct CachedSlot {
    rows_generation: u64,
    source: String,
    width_bits: u32,
    theme: Theme,
    font: Font,
    value: Rc<CachedApprovalText>,
}

pub(super) struct TextMeasure<'a> {
    pub width: f32,
    pub theme: &'a Theme,
    pub font: &'a Font,
    pub window: &'a Window,
    pub rows_generation: u64,
    pub copied_bytes: &'a ApprovalCopyCounter,
}

#[derive(Default)]
struct ItemTextCache {
    detail: Option<CachedSlot>,
    reason: Option<CachedSlot>,
}

#[derive(Default)]
pub(crate) struct ApprovalTextCache {
    items: HashMap<String, ItemTextCache>,
}

impl ApprovalTextCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        self.items.clear();
    }

    pub(crate) fn retain_ids(&mut self, keep: &HashSet<String>) {
        self.items.retain(|id, _| keep.contains(id));
    }

    pub(crate) fn clear_reason(&mut self, item_id: &str) {
        if let Some(item) = self.items.get_mut(item_id) {
            item.reason = None;
        }
    }

    pub(super) fn text(
        &mut self,
        item_id: &str,
        slot: TextSlot,
        source: &str,
        measure: TextMeasure<'_>,
    ) -> Rc<CachedApprovalText> {
        if let Some(value) = self.cached(item_id, slot, source, &measure) {
            return value;
        }
        let value = build_cached_text(source, slot, &measure);
        let added = source.len().saturating_add(value.display.text.len());
        measure.copied_bytes.add(added);
        let entry = CachedSlot {
            rows_generation: measure.rows_generation,
            source: source.to_string(),
            width_bits: measure.width.to_bits(),
            theme: *measure.theme,
            font: measure.font.clone(),
            value: value.clone(),
        };
        let item = self.items.entry(item_id.to_string()).or_default();
        match slot {
            TextSlot::Detail => item.detail = Some(entry),
            TextSlot::Reason => item.reason = Some(entry),
        }
        value
    }

    fn cached(
        &mut self,
        item_id: &str,
        slot: TextSlot,
        source: &str,
        measure: &TextMeasure<'_>,
    ) -> Option<Rc<CachedApprovalText>> {
        let item = self.items.get_mut(item_id)?;
        let entry = match slot {
            TextSlot::Detail => item.detail.as_mut(),
            TextSlot::Reason => item.reason.as_mut(),
        }?;
        let same_layout = entry.width_bits == measure.width.to_bits()
            && entry.theme == *measure.theme
            && entry.font == *measure.font;
        if !same_layout {
            return None;
        }
        if entry.rows_generation == measure.rows_generation {
            return Some(entry.value.clone());
        }
        if entry.source == source {
            entry.rows_generation = measure.rows_generation;
            return Some(entry.value.clone());
        }
        None
    }
}

fn build_cached_text(
    source: &str,
    slot: TextSlot,
    measure: &TextMeasure<'_>,
) -> Rc<CachedApprovalText> {
    let parsed = Arc::new(ApprovalText::parse(source));
    let display = approval_display(&parsed, measure.theme);
    let max_height = match slot {
        TextSlot::Detail => TIMELINE_APPROVAL_TEXT_MAX_HEIGHT,
        TextSlot::Reason => REASON_INNER_MAX_HEIGHT,
    };
    let overflows = approval_text_overflows(
        measure.window,
        &display.text,
        measure.width,
        measure.font,
        max_height,
    );
    Rc::new(CachedApprovalText {
        parsed,
        display,
        overflows,
    })
}

pub(crate) fn styled_text(display: &ApprovalDisplay) -> StyledText {
    StyledText::new(SharedString::from(display.text.clone()))
        .with_highlights(display.highlights.clone())
}

pub(crate) fn approval_display(parsed: &ApprovalText, theme: &Theme) -> ApprovalDisplay {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for (index, part) in parsed.parts.iter().enumerate() {
        if parsed.cut_after_part == Some(index) {
            push_hidden(&mut text, &mut highlights, parsed.hidden_code_units, theme);
        }
        match part {
            ApprovalTextPart::Plain(segment) => text.push_str(segment),
            ApprovalTextPart::Named(name) => push_named(&mut text, &mut highlights, name, theme),
        }
    }
    if parsed.cut_after_part == Some(parsed.parts.len()) {
        push_hidden(&mut text, &mut highlights, parsed.hidden_code_units, theme);
    }
    ApprovalDisplay {
        text: Arc::from(text),
        highlights,
    }
}

fn push_named(
    text: &mut String,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    name: &str,
    theme: &Theme,
) {
    let start = text.len();
    text.push_str(name);
    let highlight = HighlightStyle {
        color: Some(rgb(theme.palette.accent).into()),
        background_color: Some(rgb(theme.palette.code_background).into()),
        font_weight: Some(FontWeight::BOLD),
        ..HighlightStyle::default()
    };
    highlights.push((start..text.len(), highlight));
}

fn push_hidden(
    text: &mut String,
    highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
    count: usize,
    theme: &Theme,
) {
    let start = text.len();
    text.push_str(&approval_texts::hidden_units_text(count));
    let highlight = HighlightStyle {
        color: Some(rgb(theme.palette.muted_foreground).into()),
        font_style: Some(FontStyle::Italic),
        ..HighlightStyle::default()
    };
    highlights.push((start..text.len(), highlight));
}
