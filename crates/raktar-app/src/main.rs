use gpui::QuitMode;
use gpui_platform::application;

fn main() {
    application()
        .with_quit_mode(QuitMode::Default)
        .run(|cx| raktar_app::main_window::start_app(cx));
}
