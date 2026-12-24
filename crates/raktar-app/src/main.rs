#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::QuitMode;
use gpui_platform::application;
use raktar_app::second_start::{self, StartOutcome};

fn main() {
    match raktar_app::storage::app_data_dir() {
        Ok(state_home) => start_with_state_home(state_home),
        Err(_) => run_plain_app(),
    }
}

fn start_with_state_home(state_home: std::path::PathBuf) {
    match second_start::check_start(&state_home) {
        StartOutcome::First(guard) => {
            raktar_app::app_log_writer::start_app_log(&state_home);
            raktar_app::app_log_writer::install_panic_hook();
            let app = application().with_quit_mode(QuitMode::Default);
            let _ = app.on_reopen(raktar_app::main_window::reopen_main_window);
            app.run(move |cx| {
                raktar_app::main_window::start_app(cx);
                second_start::start_poll(cx, guard);
            });
        }
        StartOutcome::Second => {}
        StartOutcome::TimedOut(message) | StartOutcome::Failed(message) => {
            let app = application().with_quit_mode(QuitMode::Default);
            app.run(move |cx| {
                raktar_app::error_window::open_error_window(
                    cx,
                    raktar_app::error_notice::ErrorOrigin::Startup,
                    message,
                );
            });
        }
    }
}

fn run_plain_app() {
    raktar_app::app_log_writer::install_panic_hook();
    let app = application().with_quit_mode(QuitMode::Default);
    let _ = app.on_reopen(raktar_app::main_window::reopen_main_window);
    app.run(raktar_app::main_window::start_app);
}
