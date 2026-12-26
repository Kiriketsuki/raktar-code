//! Opens the real main window on one thread from a local JSON file.

use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{App, Context, QuitMode, Window};
use gpui_platform::application;
use raktar_app::appearance::apply_theme;
use raktar_app::catalog_data::PresentedRunRow;
use raktar_app::composer_view::ComposerView;
use raktar_app::local_connection::LocalConnectionView;
use raktar_app::local_state::{Draft, LocalState, PromotionTarget, ThreadTextKey};
use raktar_app::main_window::{AppRuntime, MainWindow, open_main_window};
use raktar_app::preferences::{AppearanceMode, DevicePreferences};
use raktar_app::queue_host::QueueCall;
use raktar_app::route_view::{CatalogData, ProjectRow, Route, ThreadData, ThreadRow};
use raktar_app::saved_text::set_thread_text;
use raktar_app::shell_runner::{ShellEvent, ShellSnapshot};
use raktar_app::state_writer::StateWriteRunner;
use raktar_app::stop_host::StopCall;
use raktar_app::system_clock::SystemClockFormat;
use raktar_app::text_field::{TextConfig, TextModel};
use raktar_app::timeline_history::{HistoryLoadPort, HistoryLoadRequest, HistoryPageOutcome};
use raktar_app::timeline_rows::EarlyMessage;
use raktar_app::window_placement::{Placement, PlacementTracker};
use raktar_app::work_panel_model::WorkPanelTab;
use raktar_client::{
    CatalogPhase, ClientError, ConnectionState, ConnectionUpdate, EditQueuedMessageInput,
    EmergencyStopInput, FailureReason, FileContentResult, RemoveQueuedMessageInput,
    StopThreadInput, ThreadNote, ThreadPhase,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const WINDOW_POLL_ATTEMPTS: usize = 200;
const WINDOW_POLL_DELAY: Duration = Duration::from_millis(25);
const PREVIEW_POLL_DELAY: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, Deserialize)]
struct ProjectFile {
    project_id: String,
    title: String,
    #[serde(default)]
    workspace_root: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ThreadFile {
    thread_id: String,
    title: String,
}

#[derive(Clone, Debug, Deserialize)]
struct EarlyFile {
    message_id: String,
    text: String,
}

#[derive(Clone, Debug, Deserialize)]
struct PictureRun {
    run_id: String,
    status: String,
}

#[derive(Clone, Deserialize)]
struct PictureHistoryPage {
    token: String,
    items: Vec<Value>,
    next_cursor: Option<String>,
    has_older_items: bool,
}

#[derive(Clone, Deserialize)]
struct PictureFile {
    project: ProjectFile,
    thread: ThreadFile,
    #[serde(default)]
    extra_threads: Vec<ThreadFile>,
    runs: Vec<Value>,
    pending_requests: Vec<Value>,
    items: Vec<Value>,
    #[serde(default)]
    has_older_items: bool,
    #[serde(default)]
    older_page_token: Option<String>,
    #[serde(default)]
    older_pages: Vec<PictureHistoryPage>,
    #[serde(default)]
    composer_text: Option<String>,
    #[serde(default)]
    early_message: Option<EarlyFile>,
    #[serde(default)]
    banner: bool,
    #[serde(default)]
    presented_run: Option<PictureRun>,
    #[serde(default)]
    stop_picture: bool,
    #[serde(default)]
    open_rows: Vec<String>,
    #[serde(default)]
    open_folds: Vec<String>,
    #[serde(default)]
    draft: Option<DraftFile>,
    #[serde(default)]
    preview_files: BTreeMap<String, String>,
    #[serde(default)]
    preview_errors: BTreeMap<String, String>,
    #[serde(default)]
    edit_queue_run_id: Option<String>,
    #[serde(default)]
    edit_queue_text: Option<String>,
    #[serde(default)]
    edit_queue_refusal: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Clone, Deserialize)]
struct DraftFile {
    draft_id: String,
    environment_id: String,
    project_id: String,
    text: String,
    thread_id: String,
    message_id: String,
}

#[derive(Clone)]
struct PictureData {
    route: Route,
    catalog: CatalogData,
    thread: ThreadData,
    composer_text: Option<String>,
    early_message: Option<EarlyMessage>,
    banner: bool,
    stop_picture: bool,
    open_rows: Vec<String>,
    open_folds: Vec<String>,
    draft: Option<DraftFile>,
    preview_files: BTreeMap<String, String>,
    preview_errors: BTreeMap<String, String>,
    edit_queue_run_id: Option<String>,
    edit_queue_text: Option<String>,
    edit_queue_refusal: Option<String>,
    older_pages: Vec<PictureHistoryPage>,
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
    print_composer_copy_time();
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
        Self::from_file(file)
    }

    fn from_file(file: PictureFile) -> Result<Self, String> {
        let catalog = picture_catalog(&file);
        let thread = picture_thread(&file)?;
        let route = match &file.draft {
            Some(draft) => Route::Draft {
                draft_id: draft.draft_id.clone(),
            },
            None => Route::Thread {
                environment_id: "picture".to_string(),
                thread_id: file.thread.thread_id.clone(),
            },
        };
        Ok(Self {
            route,
            catalog,
            thread,
            composer_text: file.composer_text,
            early_message: file.early_message.map(|early| EarlyMessage {
                message_id: early.message_id,
                text: early.text,
                created_at: None,
            }),
            banner: file.banner,
            stop_picture: file.stop_picture,
            open_rows: file.open_rows,
            open_folds: file.open_folds,
            draft: file.draft,
            preview_files: file.preview_files,
            preview_errors: file.preview_errors,
            edit_queue_run_id: file.edit_queue_run_id,
            edit_queue_text: file.edit_queue_text,
            edit_queue_refusal: file.edit_queue_refusal,
            older_pages: file.older_pages,
        })
    }
}

fn picture_catalog(file: &PictureFile) -> CatalogData {
    let mut primary = ThreadRow::plain(
        file.thread.thread_id.clone(),
        file.project.project_id.clone(),
        file.thread.title.clone(),
    );
    primary.presented_run = file.presented_run.as_ref().map(|run| PresentedRunRow {
        run_id: run.run_id.clone(),
        status: run.status.clone(),
        ..PresentedRunRow::default()
    });
    let mut threads = vec![primary];
    threads.extend(file.extra_threads.iter().map(|extra| {
        ThreadRow::plain(
            extra.thread_id.clone(),
            file.project.project_id.clone(),
            extra.title.clone(),
        )
    }));
    CatalogData {
        phase: CatalogPhase::Live,
        projects: vec![ProjectRow {
            project_id: file.project.project_id.clone(),
            title: file.project.title.clone(),
            workspace_root: file.project.workspace_root.clone(),
            updated_at: None,
        }]
        .into(),
        threads: threads.into(),
    }
}

fn parse_note(note: Option<&str>) -> Result<Option<ThreadNote>, String> {
    match note {
        None => Ok(None),
        Some("loading") => Ok(Some(ThreadNote::Loading)),
        Some("syncing") => Ok(Some(ThreadNote::Syncing)),
        Some("failed") => Ok(Some(ThreadNote::Failed)),
        Some(other) => Err(format!("unknown thread note: {other}")),
    }
}

fn picture_thread(file: &PictureFile) -> Result<ThreadData, String> {
    let note = parse_note(file.note.as_deref())?;
    Ok(ThreadData {
        environment_id: None,
        thread_id: file.thread.thread_id.clone(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: Some(file.thread.title.clone()),
        note,
        projection: Some(Arc::new(json!({
            "thread": file.thread.clone(),
            "runs": file.runs.clone(),
            "pending_requests": file.pending_requests.clone(),
            "items": file.items.clone(),
            "has_older_items": file.has_older_items,
            "older_page_token": file.older_page_token,
        }))),
        item_overrides: None,
    })
}

const COPY_BENCH_CHARS: usize = 120_000;
const BENCH_DRAFT_ID: &str = "bench-draft";
const BENCH_ENVIRONMENT_ID: &str = "bench-env";
const BENCH_THREAD_ID: &str = "bench-thread";

fn print_composer_copy_time() {
    let big = "a".repeat(COPY_BENCH_CHARS);
    let model = TextModel::new(TextConfig::multi_line()).set_value(&big, 0);
    let draft = Draft {
        draft_id: BENCH_DRAFT_ID.to_string(),
        environment_id: BENCH_ENVIRONMENT_ID.to_string(),
        project_id: "bench-project".to_string(),
        created_at_ms: 0,
        text: big.clone(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    };
    let mut draft_state = LocalState::default();
    draft_state.drafts.insert(BENCH_DRAFT_ID.to_string(), draft);
    let mut draft_runner = StateWriteRunner::memory_only(draft_state);
    let started = Instant::now();
    let copied = model.value();
    draft_runner.set_draft_text(BENCH_DRAFT_ID, copied, 0);
    let draft_us = started.elapsed().as_micros();
    let key = ThreadTextKey::new(BENCH_ENVIRONMENT_ID, BENCH_THREAD_ID);
    let thread_state = set_thread_text(LocalState::default(), &key, &big);
    let mut thread_runner = StateWriteRunner::memory_only(thread_state);
    let started = Instant::now();
    let copied = model.value();
    thread_runner.set_thread_text(&key, copied, 0);
    let thread_us = started.elapsed().as_micros();
    println!("composer_copy_time_120000_us draft={draft_us} thread={thread_us}");
}

fn start_picture(cx: &mut App, data: PictureData, palette: AppearanceMode) {
    let preferences = DevicePreferences::default().with_appearance_mode(palette);
    cx.set_global(preferences);
    cx.set_global(SystemClockFormat::load());
    apply_theme(cx, &preferences);
    cx.set_global(AppRuntime::new(
        None,
        PlacementTracker::new(picture_placement()),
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
                        inject_picture(view, window, &data, cx);
                    })
                    .is_ok()
            });
            if injected {
                if !data.preview_files.is_empty() || !data.preview_errors.is_empty() {
                    serve_preview_files(cx, data.preview_files, data.preview_errors).await;
                }
                return;
            }
            cx.background_executor().timer(WINDOW_POLL_DELAY).await;
        }
        eprintln!("timeline picture could not find the main window");
        cx.update(|cx| cx.quit());
    })
    .detach();
}

enum PreviewReply {
    File(String),
    Error(String),
}

async fn serve_preview_files(
    cx: &mut gpui::AsyncApp,
    files: BTreeMap<String, String>,
    errors: BTreeMap<String, String>,
) {
    let mut applied = HashSet::<u64>::new();
    loop {
        let alive = cx.update(|cx| {
            let Some(handle) = cx
                .windows()
                .into_iter()
                .find_map(|window| window.downcast::<MainWindow>())
            else {
                return false;
            };
            handle
                .update(cx, |view, _window, cx| {
                    apply_pending_previews(view, &files, &errors, &mut applied, cx);
                })
                .is_ok()
        });
        if !alive {
            break;
        }
        cx.background_executor().timer(PREVIEW_POLL_DELAY).await;
    }
}

fn apply_pending_previews(
    view: &mut MainWindow,
    files: &BTreeMap<String, String>,
    errors: &BTreeMap<String, String>,
    applied: &mut HashSet<u64>,
    cx: &mut Context<MainWindow>,
) {
    let state = view.current_work_panel_state();
    let pending: Vec<(u64, String, PreviewReply)> = state
        .tabs()
        .iter()
        .filter_map(|tab| match tab {
            WorkPanelTab::Preview {
                file_path, preview, ..
            } if !applied.contains(&preview.read_number) => {
                if let Some(contents) = files.get(file_path) {
                    Some((
                        preview.read_number,
                        file_path.clone(),
                        PreviewReply::File(contents.clone()),
                    ))
                } else {
                    errors.get(file_path).map(|reason| {
                        (
                            preview.read_number,
                            file_path.clone(),
                            PreviewReply::Error(reason.clone()),
                        )
                    })
                }
            }
            _ => None,
        })
        .collect();
    for (read_number, file_path, reply) in pending {
        applied.insert(read_number);
        let outcome = preview_reply_outcome(file_path, reply);
        view.apply_work_panel_preview_result(read_number, outcome, cx);
    }
}

fn preview_reply_outcome(
    file_path: String,
    reply: PreviewReply,
) -> Result<FileContentResult, ClientError> {
    match reply {
        PreviewReply::File(contents) => {
            let size = contents.len() as u64;
            Ok(FileContentResult {
                file_path,
                contents,
                size_in_bytes: size,
                is_truncated: false,
                is_read_only: None,
            })
        }
        PreviewReply::Error(reason) => {
            let mut details = serde_json::Map::new();
            details.insert("reason".to_string(), json!(reason));
            Err(ClientError::server(
                ErrorPayload::new(ErrorTag::InvalidRequest, "the file could not be read")
                    .with_details(details),
            ))
        }
    }
}

fn picture_placement() -> Placement {
    Placement {
        x: 0,
        y: 0,
        width: 1000,
        height: 700,
        maximized: false,
    }
}

fn inject_picture(
    view: &mut MainWindow,
    window: &mut Window,
    data: &PictureData,
    cx: &mut Context<MainWindow>,
) {
    if let Some(draft) = data.draft.as_ref() {
        let item = Draft {
            draft_id: draft.draft_id.clone(),
            environment_id: draft.environment_id.clone(),
            project_id: draft.project_id.clone(),
            created_at_ms: 0,
            text: draft.text.clone(),
            configured_provider: Some("local".to_string()),
            model: Some("model-1".to_string()),
            permission_mode: None,
            promotion_target: Some(PromotionTarget {
                environment_id: draft.environment_id.clone(),
                thread_id: draft.thread_id.clone(),
            }),
            first_message_id: Some(draft.message_id.clone()),
            promotion_started_this_run: true,
        };
        view.seed_picture_drafts(vec![item], cx);
    }
    view.open_route(data.route.clone(), window, cx);
    view.apply_catalog_data(data.catalog.clone(), cx);
    if !matches!(data.route, Route::Draft { .. }) {
        view.apply_thread_data(Some(data.thread.clone()), cx);
        if !data.open_rows.is_empty() {
            view.open_timeline_rows(&data.open_rows, cx);
        }
        if !data.open_folds.is_empty() {
            view.open_timeline_folds(&data.open_folds, cx);
        }
    }
    if let Some(early) = data.early_message.clone() {
        view.set_early_message(Some(early), cx);
    }
    if let Some(text) = data.composer_text.as_deref()
        && let Some(composer) = view.composer_view()
    {
        set_picture_composer_text(composer, text, cx);
    }
    let snapshot = picture_snapshot(data.banner);
    view.apply_shell_event(snapshot, Duration::ZERO, cx);
    view.poll_at(Duration::ZERO, cx);
    view.poll_at(Duration::from_secs(3), cx);
    if data.stop_picture {
        view.set_stop_call(Arc::new(PictureStopCall));
        view.press_stop_current(cx);
    }
    inject_queue_picture(view, window, data, cx);
    if !data.older_pages.is_empty() {
        install_picture_history_port(view, data.older_pages.clone(), cx);
    }
    window.activate_window();
}

fn inject_queue_picture(
    view: &mut MainWindow,
    window: &mut Window,
    data: &PictureData,
    cx: &mut Context<MainWindow>,
) {
    let Some(run_id) = data.edit_queue_run_id.as_deref() else {
        return;
    };
    let call = Arc::new(PictureQueueCall::default());
    view.set_queue_call(call.clone());
    view.start_editing_queued_message(run_id, window, cx);
    if let Some(text) = data.edit_queue_text.as_deref() {
        view.replace_composer_text(text, cx);
    }
    if let Some(reason) = data.edit_queue_refusal.as_deref() {
        view.submit_queue_edit_for_picture(cx);
        if let Some((command_id, attempt_id)) = call.last_edit_command() {
            let error = ClientError::server(ErrorPayload::new(ErrorTag::Conflict, reason));
            view.apply_shell_event(
                ShellEvent::EditQueuedMessage {
                    command_id,
                    attempt_id,
                    result: Err(error),
                },
                Duration::ZERO,
                cx,
            );
        }
    }
}

#[derive(Default)]
struct PictureQueueCall {
    last_edit: Mutex<Option<(String, u64)>>,
}

impl PictureQueueCall {
    fn last_edit_command(&self) -> Option<(String, u64)> {
        self.last_edit.lock().ok().and_then(|guard| guard.clone())
    }
}

impl QueueCall for PictureQueueCall {
    fn start_edit_queued_message(
        &self,
        command_id: String,
        attempt_id: u64,
        _input: EditQueuedMessageInput,
    ) {
        if let Ok(mut guard) = self.last_edit.lock() {
            *guard = Some((command_id, attempt_id));
        }
    }

    fn start_remove_queued_message(&self, _command_id: String, _input: RemoveQueuedMessageInput) {}
}

struct PictureHistoryPort {
    sender: mpsc::Sender<HistoryLoadRequest>,
}

impl HistoryLoadPort for PictureHistoryPort {
    fn start_history_load(&mut self, request: HistoryLoadRequest) -> Result<(), String> {
        self.sender
            .send(request)
            .map_err(|_| "picture history channel closed".to_string())
    }
}

fn install_picture_history_port(
    view: &mut MainWindow,
    pages: Vec<PictureHistoryPage>,
    cx: &mut Context<MainWindow>,
) {
    let (sender, receiver) = mpsc::channel();
    view.set_timeline_history_port(Box::new(PictureHistoryPort { sender }), cx);
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(WINDOW_POLL_DELAY).await;
            while let Ok(request) = receiver.try_recv() {
                let reply = match pages.iter().find(|page| page.token == request.token) {
                    Some(page) => Ok(HistoryPageOutcome {
                        items: page.items.clone(),
                        next_cursor: page.next_cursor.clone(),
                        has_older_items: page.has_older_items,
                    }),
                    None => Err("no older page in picture data".to_string()),
                };
                if this
                    .update(&mut *cx, |view, cx| {
                        let _ = view.finish_timeline_history_load(
                            request.request_id,
                            &request.thread_id,
                            &request.token,
                            reply,
                            cx,
                        );
                    })
                    .is_err()
                {
                    return;
                }
            }
        }
    })
    .detach();
}

struct PictureStopCall;

impl StopCall for PictureStopCall {
    fn start_stop(&self, _command_id: String, _input: StopThreadInput) {}

    fn start_emergency_stop(&self, _command_id: String, _input: EmergencyStopInput) {}
}

fn set_picture_composer_text(composer: gpui::Entity<ComposerView>, text: &str, cx: &mut App) {
    composer.update(cx, |composer, cx| composer.set_text(text, cx));
}

fn picture_snapshot(banner: bool) -> ShellEvent {
    let (state, failure) = if banner {
        (
            ConnectionState::Reconnecting,
            Some(ClientError::transport(
                FailureReason::ConnectionBreak,
                "connection break",
            )),
        )
    } else {
        (ConnectionState::Connected, None)
    };
    let view = LocalConnectionView::initial().apply_update(ConnectionUpdate {
        state,
        failure,
        retry_delay: None,
        identity: Some("picture".to_string()),
        address_generation: 0,
    });
    ShellEvent::Snapshot(ShellSnapshot {
        view,
        server_ready: true,
        readiness_seen: true,
    })
}
