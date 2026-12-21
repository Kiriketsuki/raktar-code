use gpui::{
    App, AppContext, Bounds, Context, IntoElement, QuitMode, Render, Styled, TaskExt,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, rgb, size,
};
use gpui_platform::application;
use raktar_app::appearance::{apply_theme, install_appearance_observer};
use raktar_app::preferences::DevicePreferences;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_app::theme::Theme;

const WINDOW_TITLE: &str = "Raktar Code";
const WINDOW_WIDTH: f32 = 960.0;
const WINDOW_HEIGHT: f32 = 640.0;

struct RaktarApp;

impl Render for RaktarApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = match cx.try_global::<Theme>() {
            Some(theme) => *theme,
            None => Theme::light(),
        };
        div().size_full().bg(rgb(theme.palette.background))
    }
}

fn load_preferences() -> DevicePreferences {
    match FileStateStore::open_default() {
        Ok(store) => store.load_preferences(),
        Err(_) => DevicePreferences::default(),
    }
}

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let preferences = load_preferences();
            cx.set_global(preferences);
            apply_theme(cx, &preferences);
            let bounds = Bounds::centered(None, size(px(WINDOW_WIDTH), px(WINDOW_HEIGHT)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some(WINDOW_TITLE.into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                |window, cx| {
                    install_appearance_observer(window, cx);
                    cx.new(|_| RaktarApp)
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
