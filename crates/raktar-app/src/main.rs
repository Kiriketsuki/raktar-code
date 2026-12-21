use gpui::{
    App, AppContext, Bounds, Context, IntoElement, QuitMode, Render, Styled, TaskExt,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size,
};
use gpui_platform::application;

const WINDOW_TITLE: &str = "Raktar Code";
const WINDOW_WIDTH: f32 = 960.0;
const WINDOW_HEIGHT: f32 = 640.0;

struct RaktarApp;

impl Render for RaktarApp {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

fn main() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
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
                |_, cx| cx.new(|_| RaktarApp),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
