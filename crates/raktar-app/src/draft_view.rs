//! GPUI view for the plain draft route placeholder of spec 10 B3.

use std::collections::BTreeMap;

use gpui::{
    Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb,
};

use crate::catalog_data::CatalogData;
use crate::local_state::Draft;
use crate::texts;
use crate::theme::{CONTENT_GAP, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, Theme};

pub const DRAFT_VIEW_ID: &str = "draft-view";
pub const DRAFT_NEW_THREAD_ID: &str = "draft-new-thread";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftViewContent {
    pub project_title: Option<String>,
}

pub fn draft_content(
    draft_id: &str,
    catalog: &CatalogData,
    drafts: &BTreeMap<String, Draft>,
) -> DraftViewContent {
    let project_title = drafts
        .get(draft_id)
        .and_then(|draft| catalog.project(&draft.project_id))
        .map(|project| project.title.trim().to_string())
        .filter(|title| !title.is_empty());
    DraftViewContent { project_title }
}

pub fn render_draft_view(theme: &Theme, content: &DraftViewContent) -> Div {
    let mut inner = div()
        .id(DRAFT_VIEW_ID)
        .debug_selector(|| DRAFT_VIEW_ID.to_string())
        .flex()
        .flex_col()
        .items_center()
        .gap(px(CONTENT_GAP));
    if let Some(title) = &content.project_title {
        inner = inner.child(
            div()
                .text_size(px(TEXT_SIZE_HEADING))
                .text_color(rgb(theme.palette.foreground))
                .child(title.clone()),
        );
    }
    let inner = inner.child(
        div()
            .id(DRAFT_NEW_THREAD_ID)
            .debug_selector(|| DRAFT_NEW_THREAD_ID.to_string())
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .child(texts::DRAFT_NEW_THREAD_TEXT),
    );
    div().child(inner)
}
