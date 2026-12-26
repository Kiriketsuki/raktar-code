//! Opens the real main window on a thread with sample work panel tabs.

use std::time::{Duration, Instant};

use gpui::{App, QuitMode};
use gpui_platform::application;
use raktar_app::appearance::apply_theme;
use raktar_app::file_preview_selection::PreviewPoint;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::shell_runner::ShellHandle;
use raktar_app::storage::FileStateStore;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_client::{CatalogPhase, FileContentResult, ThreadPhase};

const WINDOW_POLL_ATTEMPTS: usize = 200;
const WINDOW_POLL_DELAY: Duration = Duration::from_millis(25);
const DOCKED_WIDTH: i32 = 1400;
const OVERLAY_WIDTH: i32 = 950;
const WINDOW_HEIGHT: i32 = 850;
const WINDOW_X: i32 = 60;
const WINDOW_Y: i32 = 40;
const EIGHT_WINDOW_WIDTH: i32 = 960;
const EIGHT_WINDOW_HEIGHT: i32 = 700;
const EIGHT_WINDOW_X: i32 = 30;
const EIGHT_WINDOW_Y: i32 = 20;
const SAMPLE_SOURCE: &str = "//! Sample preview.\n\nfn main() {\n    let value = 1;\n    let total = add(value, 2);\n    println!(\"{total}\");\n}\n\nfn add(left: i32, right: i32) -> i32 {\n    let sum = left + right;\n    sum\n}\n";
const SAMPLE_README: &str = "# Raktar Code\n\nA small sample file for the preview picture.\n";
const SAMPLE_SELECTION_START_LINE: usize = 2;
const SAMPLE_SELECTION_START_BYTE: usize = 0;
const SAMPLE_SELECTION_END_LINE: usize = 5;
const SAMPLE_SELECTION_END_BYTE: usize = 23;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelMode {
    Docked,
    Overlay,
}

#[derive(Clone, Copy)]
struct Options {
    palette: AppearanceMode,
    mode: PanelMode,
    eight: bool,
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
        let eight = match args.next().as_deref() {
            None => false,
            Some("eight") => true,
            Some(other) => return Err(format!("unexpected argument: {other}")),
        };
        if let Some(extra) = args.next() {
            return Err(format!("unexpected argument: {extra}"));
        }
        Ok(Self {
            palette,
            mode,
            eight,
        })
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
        threads: vec![ThreadRow::plain("t1", "p1", " ")].into(),
    }
}

fn sample_thread() -> ThreadData {
    ThreadData {
        environment_id: None,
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
    let (x, y, width, height) = if options.eight {
        (
            EIGHT_WINDOW_X,
            EIGHT_WINDOW_Y,
            EIGHT_WINDOW_WIDTH,
            EIGHT_WINDOW_HEIGHT,
        )
    } else {
        (
            WINDOW_X,
            WINDOW_Y,
            match options.mode {
                PanelMode::Docked => DOCKED_WIDTH,
                PanelMode::Overlay => OVERLAY_WIDTH,
            },
            WINDOW_HEIGHT,
        )
    };
    let placement = Placement {
        x,
        y,
        width,
        height,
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
            if options.eight {
                open_eight_files(view, window, cx);
                window.activate_window();
                return;
            }
            view.open_work_panel_preview("src/main.rs", Some(12), window, cx);
            view.open_work_panel_preview("docs/readme.md", None, window, cx);
            if options.mode == PanelMode::Docked {
                view.open_work_panel_diff(window, cx);
            }
            view.open_work_panel_preview("src/main.rs", Some(12), window, cx);
            apply_sample_previews(view, cx);
            view.set_work_panel_preview_selection(
                PreviewPoint::new(SAMPLE_SELECTION_START_LINE, SAMPLE_SELECTION_START_BYTE),
                PreviewPoint::new(SAMPLE_SELECTION_END_LINE, SAMPLE_SELECTION_END_BYTE),
                cx,
            );
            window.activate_window();
        })
        .is_ok()
}

fn open_eight_files(
    view: &mut MainWindow,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<MainWindow>,
) {
    for index in 1..=8 {
        let path = format!("src/file_{index}.rs");
        view.open_work_panel_preview(&path, None, window, cx);
    }
    let state = view.current_work_panel_state();
    for index in 1..=8 {
        let path = format!("src/file_{index}.rs");
        let read_number = state.tabs().iter().find_map(|tab| match tab {
            raktar_app::work_panel_model::WorkPanelTab::Preview {
                file_path, preview, ..
            } if *file_path == path => Some(preview.read_number),
            _ => None,
        });
        if let Some(read_number) = read_number {
            let contents = format!(
                "//! Sample preview {index}.\n\nfn file_{index}() {{\n    println!(\"file {index}\");\n}}\n"
            );
            view.apply_work_panel_preview_result(
                read_number,
                Ok(FileContentResult {
                    file_path: path,
                    size_in_bytes: contents.len() as u64,
                    contents,
                    is_truncated: false,
                    is_read_only: None,
                }),
                cx,
            );
        }
    }
}

fn apply_sample_previews(view: &mut MainWindow, cx: &mut gpui::Context<MainWindow>) {
    let state = view.current_work_panel_state();
    for (path, contents) in [
        ("src/main.rs", SAMPLE_SOURCE),
        ("docs/readme.md", SAMPLE_README),
    ] {
        let read_number = state.tabs().iter().find_map(|tab| match tab {
            raktar_app::work_panel_model::WorkPanelTab::Preview {
                file_path, preview, ..
            } if file_path == path => Some(preview.read_number),
            _ => None,
        });
        if let Some(read_number) = read_number {
            view.apply_work_panel_preview_result(
                read_number,
                Ok(FileContentResult {
                    file_path: path.to_string(),
                    contents: contents.to_string(),
                    size_in_bytes: contents.len() as u64,
                    is_truncated: false,
                    is_read_only: None,
                }),
                cx,
            );
        }
    }
}
