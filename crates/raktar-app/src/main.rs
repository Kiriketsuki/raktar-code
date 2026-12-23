use gpui::QuitMode;
use gpui_platform::application;

fn main() {
    let app = application().with_quit_mode(QuitMode::Default);
    let _ = app.on_reopen(|cx| raktar_app::main_window::reopen_main_window(cx));
    app.run(|cx| raktar_app::main_window::start_app(cx));
}
