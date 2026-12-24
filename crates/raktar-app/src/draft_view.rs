//! GPUI view for the draft route of spec 10 B1 to B5, B34, B67 and B70 to B75.

use gpui::prelude::*;
use gpui::{
    Div, Entity, InteractiveElement, ParentElement, Stateful, Styled, WeakEntity, div, px, rgb,
};

use crate::composer_host::render_limit_notice;
use crate::composer_view::ComposerView;
use crate::draft_model::{
    DraftHeading, DraftViewContent, draft_composer_block_height, draft_composer_top,
};
use crate::main_window::MainWindow;
use crate::notice_view::StandingNoticeView;
use crate::texts;
use crate::theme::{COMPOSER_STATUS_HEIGHT, CONTENT_GAP, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, Theme};
use crate::timeline_view::TimelineView;

pub const DRAFT_VIEW_ID: &str = "draft-view";
pub const DRAFT_HEADING_ID: &str = "draft-heading";
pub const DRAFT_COMPOSER_ID: &str = "draft-composer";
pub const DRAFT_SEND_STATUS_ID: &str = "draft-send-status";

pub struct DraftRenderInput {
    pub content: DraftViewContent,
    pub composer: Option<Entity<ComposerView>>,
    pub composer_height: f32,
    pub composer_width: f32,
    pub provider_line: Option<String>,
    pub send_row: Div,
    pub below_mode_row: Option<Div>,
    pub timeline: Option<Entity<TimelineView>>,
    pub limit_notice: Option<String>,
    pub banner: Option<Entity<StandingNoticeView>>,
    pub banner_height: f32,
    pub window_height: f32,
    pub area_height: f32,
    pub on_area_width: WeakEntity<MainWindow>,
}

pub fn render_draft_view(theme: &Theme, input: DraftRenderInput) -> Div {
    if input.content.promoting {
        return render_promoting_draft(
            theme,
            DraftComposerParts {
                composer: input.composer,
                composer_height: input.composer_height,
                composer_width: input.composer_width,
                provider_line: input.provider_line,
                send_row: input.send_row,
                below_mode_row: input.below_mode_row,
                limit_notice: input.limit_notice,
                banner: input.banner,
                timeline: input.timeline,
            },
            input.on_area_width,
        );
    }
    render_placed_draft(theme, input)
}

fn render_placed_draft(theme: &Theme, input: DraftRenderInput) -> Div {
    let has_below_mode = input.below_mode_row.is_some();
    let block_height = draft_composer_block_height(
        input.composer_height,
        input.provider_line.is_some(),
        true,
        has_below_mode,
    );
    let heading_text = match input.content.heading {
        DraftHeading::Project(title) => title,
        DraftHeading::Unavailable => texts::DRAFT_PROJECT_UNAVAILABLE_TEXT.to_string(),
    };
    let top = draft_composer_top(
        input.area_height,
        input.window_height,
        block_height + input.banner_height,
    );
    let heading_bottom = (input.area_height - top + CONTENT_GAP).max(0.0);
    let frame = draft_frame(theme, heading_text, heading_bottom);
    let frame = frame.child(draft_composer_area(
        theme,
        DraftComposerParts {
            composer: input.composer,
            composer_height: input.composer_height,
            composer_width: input.composer_width,
            provider_line: input.provider_line,
            send_row: input.send_row,
            below_mode_row: input.below_mode_row,
            limit_notice: None,
            banner: None,
            timeline: None,
        },
        top,
        block_height,
    ));
    let frame = match input.limit_notice {
        Some(text) => {
            let bottom = (input.area_height - top + CONTENT_GAP).max(0.0);
            frame.child(draft_limit_notice(theme, text, bottom))
        }
        None => frame,
    };
    let frame = match input.banner {
        Some(banner) => frame.child(draft_banner(banner, top + block_height + CONTENT_GAP)),
        None => frame,
    };
    draft_area(frame, input.on_area_width)
}

struct DraftComposerParts {
    composer: Option<Entity<ComposerView>>,
    composer_height: f32,
    composer_width: f32,
    provider_line: Option<String>,
    send_row: Div,
    below_mode_row: Option<Div>,
    limit_notice: Option<String>,
    banner: Option<Entity<StandingNoticeView>>,
    timeline: Option<Entity<TimelineView>>,
}

fn draft_composer_area(
    theme: &Theme,
    parts: DraftComposerParts,
    top: f32,
    block_height: f32,
) -> Stateful<Div> {
    div()
        .id(DRAFT_COMPOSER_BLOCK_ID)
        .debug_selector(|| DRAFT_COMPOSER_BLOCK_ID.to_string())
        .absolute()
        .top(px(top))
        .h(px(block_height))
        .left(px(0.0))
        .right(px(0.0))
        .flex()
        .justify_center()
        .child(draft_composer_column(theme, parts))
}

const DRAFT_COMPOSER_BLOCK_ID: &str = "draft-composer-block";

fn draft_composer_column(theme: &Theme, parts: DraftComposerParts) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .w(px(parts.composer_width))
        .gap(px(CONTENT_GAP))
        .flex_none();
    if let Some(text) = parts.limit_notice {
        column = column.child(render_limit_notice(theme, text));
    }
    if let Some(composer) = parts.composer {
        column = column.child(
            div()
                .id("draft-composer")
                .debug_selector(|| DRAFT_COMPOSER_ID.to_string())
                .h(px(parts.composer_height))
                .child(composer),
        );
    }
    if let Some(line) = parts.provider_line {
        column = column.child(provider_line_view(theme, line));
    }
    column = column.child(parts.send_row);
    if let Some(below_mode) = parts.below_mode_row {
        column = column.child(below_mode);
    }
    if let Some(banner) = parts.banner {
        column = column.child(banner);
    }
    column
}

fn render_promoting_draft(
    theme: &Theme,
    parts: DraftComposerParts,
    on_area_width: WeakEntity<MainWindow>,
) -> Div {
    let timeline = match parts.timeline.clone() {
        Some(timeline) => div().flex().flex_col().size_full().child(timeline),
        None => div(),
    };
    let composer_column = draft_composer_column(theme, parts);
    let area = div()
        .id(DRAFT_VIEW_ID)
        .debug_selector(|| DRAFT_VIEW_ID.to_string())
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .min_w(px(0.0))
        .child(div().flex_1().min_h(px(0.0)).w_full().child(timeline))
        .child(
            div()
                .flex()
                .flex_col()
                .w_full()
                .flex_none()
                .items_center()
                .child(composer_column),
        );
    div()
        .flex()
        .flex_col()
        .flex_1()
        .w_full()
        .h_full()
        .min_w(px(0.0))
        .child(area)
        .on_children_prepainted(move |bounds, _window, cx| {
            let width = bounds
                .iter()
                .map(|bounds| bounds.size.width.as_f32())
                .fold(0.0, f32::max);
            if width > 0.0 {
                let _ =
                    on_area_width.update(cx, |view, cx| view.observe_draft_area_width(width, cx));
            }
        })
}

fn provider_line_view(theme: &Theme, text: String) -> Stateful<Div> {
    div()
        .id(DRAFT_SEND_STATUS_ID)
        .debug_selector(|| DRAFT_SEND_STATUS_ID.to_string())
        .role(gpui::Role::Alert)
        .aria_label(text.clone())
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .h(px(COMPOSER_STATUS_HEIGHT))
        .child(text)
}

fn draft_area(frame: Stateful<Div>, on_area_width: WeakEntity<MainWindow>) -> Div {
    div()
        .relative()
        .flex_1()
        .w_full()
        .h_full()
        .min_w(px(0.0))
        .child(frame)
        .on_children_prepainted(move |bounds, _window, cx| {
            let width = bounds
                .iter()
                .map(|bounds| bounds.size.width.as_f32())
                .fold(0.0, f32::max);
            if width > 0.0 {
                let _ =
                    on_area_width.update(cx, |view, cx| view.observe_draft_area_width(width, cx));
            }
        })
}

fn draft_frame(theme: &Theme, heading_text: String, heading_bottom: f32) -> Stateful<Div> {
    div()
        .id(DRAFT_VIEW_ID)
        .debug_selector(|| DRAFT_VIEW_ID.to_string())
        .relative()
        .size_full()
        .child(draft_heading(theme, heading_text, heading_bottom))
}

fn draft_heading(theme: &Theme, heading_text: String, heading_bottom: f32) -> Div {
    div()
        .absolute()
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(heading_bottom))
        .flex()
        .justify_center()
        .child(
            div()
                .id(DRAFT_HEADING_ID)
                .debug_selector(|| DRAFT_HEADING_ID.to_string())
                .accessibility_id(DRAFT_HEADING_ID)
                .role(gpui::Role::Heading)
                .aria_label(heading_text.clone())
                .text_size(px(TEXT_SIZE_HEADING))
                .text_color(rgb(theme.palette.foreground))
                .child(heading_text),
        )
}

fn draft_limit_notice(theme: &Theme, text: String, bottom: f32) -> Div {
    div()
        .absolute()
        .left(px(0.0))
        .right(px(0.0))
        .bottom(px(bottom))
        .flex()
        .justify_center()
        .child(render_limit_notice(theme, text))
}

fn draft_banner(banner: Entity<StandingNoticeView>, top: f32) -> Stateful<Div> {
    div()
        .id("draft-composer-banner")
        .absolute()
        .left(px(0.0))
        .right(px(0.0))
        .top(px(top))
        .flex()
        .justify_center()
        .child(banner)
}
