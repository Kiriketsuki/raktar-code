//! Integration tests for Linux font wiring of spec 11 B48 and A14.

mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use gpui::{
    App, AppContext, Bounds, Font, TestAppContext, VisualTestContext, WindowBounds, WindowOptions,
    px, size,
};
use raktar_app::error_notice::ErrorOrigin;
use raktar_app::error_window::ErrorDialog;
use raktar_app::file_diff_view::diff_line_font;
use raktar_app::file_preview_view::preview_line_font;
use raktar_app::font_choice::{ChosenFonts, choose_linux_fonts};
use raktar_app::main_window::{AppRuntime, open_main_window};
use raktar_app::message_text_view::MessageTextView;
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::text_field::{TextConfig, TextFieldProps, TextFieldView, TextModel};
use raktar_app::theme::{self, ERROR_DIALOG_HEIGHT, ERROR_DIALOG_WIDTH, Theme};
use raktar_app::window_placement::{PlacementTracker, initial_placement};

const SYSTEM_UI_FONT: &str = ".SystemUIFont";
const CHOSEN_TEXT_FAMILY: &str = "Inter";
const CHOSEN_CODE_FAMILY: &str = "JetBrains Mono";
const OVERFLOW_SECTION_COUNT: usize = 60;
const RICH_MESSAGE: &str = concat!(
    "Read **bold text**, *italic text*, `inline_code`, and `src/main.rs:12`.\n\n",
    "```rust\n",
    "fn main() {\n",
    "    println!(\"hello\");\n",
    "}\n",
    "```\n",
);

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "raktar-linux-fonts-{name}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn chosen_sample() -> ChosenFonts {
    let installed = [
        "Ubuntu".to_string(),
        CHOSEN_TEXT_FAMILY.to_string(),
        "DejaVu Sans Mono".to_string(),
        CHOSEN_CODE_FAMILY.to_string(),
    ];
    choose_linux_fonts(&installed)
}

fn assert_chosen_fonts(cx: &App, text_family: &str, code_family: &str) {
    assert_eq!(theme::text_font_family(cx).as_deref(), Some(text_family));
    let text_font = theme::text_font(cx);
    assert_eq!(text_font.family.as_ref(), text_family);
    assert_ne!(text_font.family.as_ref(), SYSTEM_UI_FONT);
    let code_font = theme::code_font(cx);
    assert_eq!(code_font.family.as_ref(), code_family);
    assert_ne!(code_font.family.as_ref(), theme::CODE_FONT_FAMILY);
    let diff_font = diff_line_font(cx);
    assert_eq!(diff_font, code_font);
    assert_eq!(diff_font.family.as_ref(), code_family);
    let preview_font = preview_line_font(cx);
    assert_eq!(preview_font, code_font);
    assert_eq!(preview_font.family.as_ref(), code_family);
}

fn assert_fallback_fonts(cx: &App) {
    assert_eq!(theme::text_font_family(cx), None);
    assert_eq!(theme::text_font(cx), Font::default());
    let default_code = theme::default_code_font();
    assert_eq!(theme::code_font(cx), default_code);
    assert_eq!(diff_line_font(cx), default_code);
    assert_eq!(preview_line_font(cx), default_code);
}

fn overflowing_message() -> String {
    let mut out = String::new();
    for index in 0..OVERFLOW_SECTION_COUNT {
        out.push_str(&format!(
            "Section {index}: **bold-{index}**, *italic-{index}*, `code_{index}`, \
and `src/mod_{index}.rs:{index}`.\n\n"
        ));
        out.push_str("```rust\n");
        out.push_str(&format!("fn step_{index}() -> usize {{ {index} }}\n"));
        out.push_str("```\n\n");
    }
    out
}

fn draw_main_window(cx: &mut TestAppContext, name: &str, chosen: ChosenFonts) {
    let dir = TempDir::new(name);
    cx.update(|app| {
        app.set_global(AppRuntime::new(
            None::<ShellHandle>,
            PlacementTracker::new(initial_placement(None, None, None, &[])),
            Some(FileStateStore::new(dir.path())),
            Instant::now(),
        ));
        theme::set_app_fonts(app, chosen);
        open_main_window(app);
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
}

fn draw_error_dialog(cx: &mut TestAppContext, chosen: ChosenFonts) {
    cx.update(|app| {
        app.set_global(Theme::light());
        theme::set_app_fonts(app, chosen);
        let bounds = Bounds::centered(
            None,
            size(px(ERROR_DIALOG_WIDTH), px(ERROR_DIALOG_HEIGHT)),
            app,
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        };
        let opened = app.open_window(options, move |_window, cx| {
            cx.new(move |cx| {
                ErrorDialog::with_quit(
                    "Startup check message for font wiring.".to_string(),
                    ErrorOrigin::Startup,
                    Arc::new(|_| {}),
                    cx,
                )
                .with_log_folder("Log files: /example/logs".to_string())
            })
        });
        app.spawn(async move |_cx| {
            let _handle = opened.await.expect("open error dialog");
        })
        .detach();
    });
    cx.run_until_parked();
    let window = cx.windows()[0];
    let mut visual = VisualTestContext::from_window(window, cx);
    support::activate(&mut visual);
    support::draw(&mut visual);
}

fn draw_text_field(cx: &mut TestAppContext, chosen: ChosenFonts) {
    cx.update(|app| {
        app.set_global(Theme::light());
        theme::set_app_fonts(app, chosen);
    });
    let parts = support::open_parts(cx);
    let (field, visual) = cx.add_window_view(move |window, cx| {
        TextFieldView::new(
            window,
            cx,
            parts,
            TextModel::new(TextConfig::single_line()),
            TextFieldProps::new("Message"),
        )
    });
    support::activate(visual);
    field.update_in(visual, |view, window, cx| view.focus(window, cx));
    support::draw(visual);
}

fn draw_message_view(cx: &mut TestAppContext, chosen: ChosenFonts, text: &str) -> String {
    cx.update(|app| {
        app.set_global(Theme::light());
        theme::set_app_fonts(app, chosen);
    });
    let message = text.to_string();
    let (_view, visual) =
        cx.add_window_view(move |_, cx| MessageTextView::new(&message, false, cx));
    support::activate(visual);
    support::draw(visual);
    support::a11y_tree(visual)
}

#[gpui::test]
fn b48_a14_chosen_fonts_update_all_theme_and_code_readers(cx: &mut TestAppContext) {
    let chosen = chosen_sample();
    assert_eq!(chosen.text.as_deref(), Some(CHOSEN_TEXT_FAMILY));
    assert_eq!(chosen.code.as_deref(), Some(CHOSEN_CODE_FAMILY));
    cx.update(|app| {
        theme::set_app_fonts(app, chosen);
        assert_chosen_fonts(app, CHOSEN_TEXT_FAMILY, CHOSEN_CODE_FAMILY);
    });
}

#[gpui::test]
fn b48_a14_empty_chosen_fonts_fall_back_cleanly(cx: &mut TestAppContext) {
    cx.update(|app| {
        theme::set_app_fonts(app, ChosenFonts::default());
        assert_fallback_fonts(app);
    });
}

#[gpui::test]
fn b48_a14_main_window_draws_with_chosen_fonts(cx: &mut TestAppContext) {
    draw_main_window(cx, "chosen-main", chosen_sample());
    cx.update(|app| assert_chosen_fonts(app, CHOSEN_TEXT_FAMILY, CHOSEN_CODE_FAMILY));
}

#[gpui::test]
fn b48_a14_main_window_draws_with_fallback_fonts(cx: &mut TestAppContext) {
    draw_main_window(cx, "fallback-main", ChosenFonts::default());
    cx.update(|app| assert_fallback_fonts(app));
}

#[gpui::test]
fn b48_a14_error_dialog_draws_with_chosen_fonts(cx: &mut TestAppContext) {
    draw_error_dialog(cx, chosen_sample());
    cx.update(|app| assert_chosen_fonts(app, CHOSEN_TEXT_FAMILY, CHOSEN_CODE_FAMILY));
}

#[gpui::test]
fn b48_a14_error_dialog_draws_with_fallback_fonts(cx: &mut TestAppContext) {
    draw_error_dialog(cx, ChosenFonts::default());
    cx.update(|app| assert_fallback_fonts(app));
}

#[gpui::test]
fn b48_a14_text_field_draws_with_chosen_fonts(cx: &mut TestAppContext) {
    draw_text_field(cx, chosen_sample());
    cx.update(|app| assert_chosen_fonts(app, CHOSEN_TEXT_FAMILY, CHOSEN_CODE_FAMILY));
}

#[gpui::test]
fn b48_a14_text_field_draws_with_fallback_fonts(cx: &mut TestAppContext) {
    draw_text_field(cx, ChosenFonts::default());
    cx.update(|app| assert_fallback_fonts(app));
}

#[gpui::test]
fn b48_a14_message_view_draws_with_chosen_fonts(cx: &mut TestAppContext) {
    let tree = draw_message_view(cx, chosen_sample(), RICH_MESSAGE);
    assert!(tree.contains("inline_code"));
    assert!(tree.contains("src/main.rs:12"));
    assert!(tree.contains("\"role\": \"Code\""));
    cx.update(|app| assert_chosen_fonts(app, CHOSEN_TEXT_FAMILY, CHOSEN_CODE_FAMILY));
}

#[gpui::test]
fn b48_a14_message_view_draws_with_fallback_fonts(cx: &mut TestAppContext) {
    let tree = draw_message_view(cx, ChosenFonts::default(), RICH_MESSAGE);
    assert!(tree.contains("inline_code"));
    assert!(tree.contains("src/main.rs:12"));
    assert!(tree.contains("\"role\": \"Code\""));
    cx.update(|app| assert_fallback_fonts(app));
}

#[gpui::test]
fn b48_a14_overflowing_message_draws_with_chosen_fonts(cx: &mut TestAppContext) {
    let text = overflowing_message();
    let tree = draw_message_view(cx, chosen_sample(), &text);
    assert!(tree.contains("code_0"));
    assert!(tree.contains("\"role\": \"Code\""));
    cx.update(|app| assert_chosen_fonts(app, CHOSEN_TEXT_FAMILY, CHOSEN_CODE_FAMILY));
}
