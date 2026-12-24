//! Opens the real main window on a thread with sample work panel tabs.

use std::time::{Duration, Instant};

use gpui::{App, QuitMode};
use gpui_platform::application;
use raktar_app::appearance::apply_theme;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, ThreadPhase};

const WINDOW_POLL_ATTEMPTS: usize = 200;
const WINDOW_POLL_DELAY: Duration = Duration::from_millis(25);
const DOCKED_WIDTH: i32 = 1400;
const OVERLAY_WIDTH: i32 = 950;
const WINDOW_HEIGHT: i32 = 850;
const WINDOW_X: i32 = 60;
const WINDOW_Y: i32 = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelMode {
    Docked,
    Overlay,
}

#[derive(Clone, Copy)]
struct Options {
    palette: AppearanceMode,
    mode: PanelMode,
}

fn main() {
    if let Err(message) = run() {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let options = Options::parse(std::env::args().skip(1))?;
    let app = application().with_quit_mode(QuitMode::Default);
    app.run(move |cx| start_picture(cx, options));
    Ok(())
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let palette = match args.next().as_deref() {
            None | Some("light") => AppearanceMode::Light,
            Some("dark") => AppearanceMode::Dark,
            Some(other) => return Err(format!("unknown palette: {other}")),
        };
        let mode = match args.next().as_deref() {
            None | Some("docked") => PanelMode::Docked,
            Some("overlay") => PanelMode::Overlay,
            Some(other) => return Err(format!("unknown mode: {other}")),
        };
        if let Some(extra) = args.next() {
            return Err(format!("unexpected argument: {extra}"));
        }
        Ok(Self { palette, mode })
    }
}

fn sample_route() -> Route {
    Route::Thread {
        environment_id: "picture".to_string(),
        thread_id: "t1".to_string(),
    }
}

fn sample_catalog() -> CatalogData {
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: "p1".to_string(),
            title: "Raktar Code".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]
        .into(),
        threads: vec![ThreadRow {
            thread_id: "t1".to_string(),
            project_id: "p1".to_string(),
            title: " ".to_string(),
            retired: false,
            created_at: None,
            last_person_message_at: None,
            provider: String::new(),
            presented_run: None,
        }]
        .into(),
    }
}

fn sample_thread() -> ThreadData {
    ThreadData {
        thread_id: "t1".to_string(),
        revision: 0,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: None,
        item_overrides: None,
    }
}

fn start_picture(cx: &mut App, options: Options) {
    let preferences = DevicePreferences::default().with_appearance_mode(options.palette);
    cx.set_global(preferences);
    apply_theme(cx, &preferences);
    let placement = Placement {
        x: WINDOW_X,
        y: WINDOW_Y,
        width: match options.mode {
            PanelMode::Docked => DOCKED_WIDTH,
            PanelMode::Overlay => OVERLAY_WIDTH,
        },
        height: WINDOW_HEIGHT,
        maximized: false,
    };
    cx.set_global(AppRuntime::new(
        None::<ShellHandle>,
        PlacementTracker::new(placement),
        None::<FileStateStore>,
        Instant::now(),
    ));
    open_main_window(cx);
    cx.spawn(async move |cx| {
        for _ in 0..WINDOW_POLL_ATTEMPTS {
            if cx.update(|cx| inject_picture(cx, options)) {
                return;
            }
            cx.background_executor().timer(WINDOW_POLL_DELAY).await;
        }
        eprintln!("work panel picture could not find the main window");
        cx.update(|cx| cx.quit());
    })
    .detach();
}

fn inject_picture(cx: &mut App, options: Options) -> bool {
    let Some(handle) = cx
        .windows()
        .into_iter()
        .find_map(|window| window.downcast::<MainWindow>())
    else {
        return false;
    };
    handle
        .update(cx, |view, window, cx| {
            view.open_route(sample_route(), window, cx);
            view.apply_catalog_data(sample_catalog(), cx);
            view.apply_thread_data(Some(sample_thread()), cx);
            view.open_work_panel_preview("src/main.rs", Some(12), window, cx);
            view.open_work_panel_preview("docs/readme.md", None, window, cx);
            if options.mode == PanelMode::Docked {
                view.open_work_panel_diff(window, cx);
            }
            window.activate_window();
        })
        .is_ok()
}
