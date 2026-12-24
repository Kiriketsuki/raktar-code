//! Opens the real main window on one thread from a local JSON file.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, QuitMode};
use gpui_platform::application;
use raktar_app::appearance::apply_theme;
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::system_clock::SystemClockFormat;
use raktar_app::window_placement::{PlacementTracker, default_placement};
use raktar_client::{CatalogPhase, ThreadPhase};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const WINDOW_POLL_ATTEMPTS: usize = 200;
const WINDOW_POLL_DELAY: Duration = Duration::from_millis(25);

#[derive(Clone, Debug, Deserialize)]
struct ProjectFile {
    project_id: String,
    title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ThreadFile {
    thread_id: String,
    title: String,
}

#[derive(Clone, Deserialize)]
struct PictureFile {
    project: ProjectFile,
    thread: ThreadFile,
    runs: Vec<Value>,
    pending_requests: Vec<Value>,
    items: Vec<Value>,
}

#[derive(Clone)]
struct PictureData {
    route: Route,
    catalog: CatalogData,
    thread: ThreadData,
}

struct Options {
    path: String,
    palette: AppearanceMode,
}

fn main() {
    if let Err(message) = run() {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let options = Options::parse(std::env::args().skip(1))?;
    let data = PictureData::load(&options.path)?;
    let app = application().with_quit_mode(QuitMode::Default);
    app.run(move |cx| start_picture(cx, data, options.palette));
    Ok(())
}

impl Options {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let path = args
            .next()
            .ok_or_else(|| "usage: timeline_picture <data.json> [light|dark]".to_string())?;
        let palette = match args.next().as_deref() {
            None | Some("light") => AppearanceMode::Light,
            Some("dark") => AppearanceMode::Dark,
            Some(other) => return Err(format!("unknown palette: {other}")),
        };
        if let Some(extra) = args.next() {
            return Err(format!("unexpected argument: {extra}"));
        }
        Ok(Self { path, palette })
    }
}

impl PictureData {
    fn load(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {path}: {error}"))?;
        let file: PictureFile = serde_json::from_str(&text)
            .map_err(|error| format!("could not parse {path}: {error}"))?;
        let projection = json!({
            "thread": file.thread.clone(),
            "runs": file.runs,
            "pending_requests": file.pending_requests,
            "items": file.items,
        });
        let route = Route::Thread {
            environment_id: "picture".to_string(),
            thread_id: file.thread.thread_id.clone(),
        };
        let catalog = CatalogData {
            phase: CatalogPhase::Live,
            projects: vec![ProjectRow {
                project_id: file.project.project_id.clone(),
                title: file.project.title.clone(),
                workspace_root: String::new(),
                updated_at: None,
            }]
            .into(),
            threads: vec![ThreadRow {
                thread_id: file.thread.thread_id.clone(),
                project_id: file.project.project_id,
                title: file.thread.title.clone(),
                retired: false,
                created_at: None,
                last_person_message_at: None,
                provider: String::new(),
                presented_run: None,
            }]
            .into(),
        };
        let thread = ThreadData {
            thread_id: file.thread.thread_id,
            revision: 1,
            phase: ThreadPhase::Live,
            has_projection: true,
            failure: None,
            absent: false,
            title: Some(file.thread.title),
            note: None,
            projection: Some(Arc::new(projection)),
            item_overrides: None,
        };
        Ok(Self {
            route,
            catalog,
            thread,
        })
    }
}

fn start_picture(cx: &mut App, data: PictureData, palette: AppearanceMode) {
    let preferences = DevicePreferences::default().with_appearance_mode(palette);
    cx.set_global(preferences);
    cx.set_global(SystemClockFormat::load());
    apply_theme(cx, &preferences);
    cx.set_global(AppRuntime::new(
        None,
        PlacementTracker::new(default_placement(None)),
        None,
        Instant::now(),
    ));
    open_main_window(cx);
    cx.spawn(async move |cx| {
        for _ in 0..WINDOW_POLL_ATTEMPTS {
            let injected = cx.update(|cx| {
                let Some(handle) = cx
                    .windows()
                    .into_iter()
                    .find_map(|window| window.downcast::<MainWindow>())
                else {
                    return false;
                };
                handle
                    .update(cx, |view, window, cx| {
                        view.open_route(data.route.clone(), window, cx);
                        view.apply_catalog_data(data.catalog.clone(), cx);
                        view.apply_thread_data(Some(data.thread.clone()), cx);
                        window.activate_window();
                    })
                    .is_ok()
            });
            if injected {
                return;
            }
            cx.background_executor().timer(WINDOW_POLL_DELAY).await;
        }
        eprintln!("timeline picture could not find the main window");
        cx.update(|cx| cx.quit());
    })
    .detach();
}
