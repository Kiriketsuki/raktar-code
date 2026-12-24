//! GPUI view for the draft route of spec 10 B1 to B5, B34, B67 and B70 to B72.

use gpui::{
    Div, Entity, InteractiveElement, ParentElement, Stateful, Styled, WeakEntity, div, px, rgb,
};

use crate::composer_host::render_limit_notice;
use crate::composer_view::ComposerView;
use crate::draft_model::{DraftHeading, DraftViewContent, draft_composer_top};
use crate::main_window::MainWindow;
use crate::notice_view::StandingNoticeView;
use crate::texts;
use crate::theme::{CONTENT_GAP, TEXT_SIZE_HEADING, Theme};

pub const DRAFT_VIEW_ID: &str = "draft-view";
pub const DRAFT_HEADING_ID: &str = "draft-heading";
pub const DRAFT_COMPOSER_ID: &str = "draft-composer";

pub struct DraftRenderInput {
    pub content: DraftViewContent,
    pub composer: Option<Entity<ComposerView>>,
    pub composer_height: f32,
    pub limit_notice: Option<String>,
    pub banner: Option<Entity<StandingNoticeView>>,
    pub banner_height: f32,
    pub window_height: f32,
    pub area_height: f32,
    pub on_area_width: WeakEntity<MainWindow>,
}

pub fn render_draft_view(theme: &Theme, input: DraftRenderInput) -> Div {
    let DraftRenderInput {
        content,
        composer,
        composer_height,
        limit_notice,
        banner,
        banner_height,
        window_height,
        area_height,
        on_area_width,
    } = input;
    let heading_text = match content.heading {
        DraftHeading::Project(title) => title,
        DraftHeading::Unavailable => texts::DRAFT_PROJECT_UNAVAILABLE_TEXT.to_string(),
    };
    let top = draft_composer_top(area_height, window_height, composer_height + banner_height);
    let heading_bottom = (area_height - top + CONTENT_GAP).max(0.0);
    let frame = draft_frame(theme, heading_text, heading_bottom);
    let frame = draft_children(
        frame,
        theme,
        composer,
        composer_height,
        limit_notice,
        banner,
        top,
        area_height,
    );
    draft_area(frame, on_area_width)
}

#[allow(clippy::too_many_arguments)]
fn draft_children(
    frame: Stateful<Div>,
    theme: &Theme,
    composer: Option<Entity<ComposerView>>,
    composer_height: f32,
    limit_notice: Option<String>,
    banner: Option<Entity<StandingNoticeView>>,
    top: f32,
    area_height: f32,
) -> Stateful<Div> {
    let frame = match composer {
        Some(composer) => frame.child(draft_composer(composer, top, composer_height)),
        None => frame,
    };
    let frame = match limit_notice {
        Some(text) => {
            let bottom = (area_height - top + CONTENT_GAP).max(0.0);
            frame.child(draft_limit_notice(theme, text, bottom))
        }
        None => frame,
    };
    match banner {
        Some(banner) => frame.child(draft_banner(banner, top + composer_height + CONTENT_GAP)),
        None => frame,
    }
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
                .text_size(px(TEXT_SIZE_HEADING))
                .text_color(rgb(theme.palette.foreground))
                .child(heading_text),
        )
}

fn draft_composer(composer: Entity<ComposerView>, top: f32, height: f32) -> Stateful<Div> {
    div()
        .id(DRAFT_COMPOSER_ID)
        .debug_selector(|| DRAFT_COMPOSER_ID.to_string())
        .absolute()
        .top(px(top))
        .h(px(height))
        .left(px(0.0))
        .right(px(0.0))
        .flex()
        .justify_center()
        .child(composer)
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
