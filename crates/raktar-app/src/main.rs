#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::QuitMode;
use gpui_platform::application;

fn main() {
    if let Ok(state_home) = raktar_app::storage::app_data_dir() {
        raktar_app::app_log_writer::start_app_log(&state_home);
    }
    raktar_app::app_log_writer::install_panic_hook();
    let app = application().with_quit_mode(QuitMode::Default);
    let _ = app.on_reopen(raktar_app::main_window::reopen_main_window);
    app.run(raktar_app::main_window::start_app);
}
