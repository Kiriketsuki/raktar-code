//! Work panel one-file diff reads, clipboard, layout, wrap and whitespace handling.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, ClickEvent, ClipboardItem, Context, FocusHandle, Window};

use raktar_client::{ClientError, FileDiffResult};

use crate::control_look::{control_focus_handle, window_focus_origin};
use crate::file_diff_model::{
    DiffLayout, FileDiffError, FileDiffOutcome, REASON_DIFF_READ_FAILED,
    file_diff_error_from_client_error,
};
use crate::file_diff_view::{FileDiffHandlers, FileDiffLists};
use crate::main_window::MainWindow;
use crate::shell_runner::FileDiffReply;
use crate::timeline_view::TimelineEvent;
use crate::work_panel_model::{DiffListSync, WorkPanelThreadKey};

const DIFF_COPY_FEEDBACK: Duration = Duration::from_secs(2);
const PLATFORM_FIELD: &str = "platform";
const OS_FIELD: &str = "os";

type DiffClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct FileDiffControls {
    layout: FocusHandle,
    wrap: FocusHandle,
    whitespace: FocusHandle,
    body: FocusHandle,
    copy_path: FocusHandle,
}

pub(super) struct FileDiffRuntime {
    lists: BTreeMap<WorkPanelThreadKey, FileDiffLists>,
    controls: BTreeMap<WorkPanelThreadKey, FileDiffControls>,
}

impl FileDiffRuntime {
    pub(super) fn new() -> Self {
        Self {
            lists: BTreeMap::new(),
            controls: BTreeMap::new(),
        }
    }

    pub(super) fn ensure_for_thread(
        &mut self,
        key: &WorkPanelThreadKey,
        cx: &mut Context<MainWindow>,
    ) {
        self.controls
            .entry(key.clone())
            .or_insert_with(|| FileDiffControls {
                layout: control_focus_handle(cx),
                wrap: control_focus_handle(cx),
                whitespace: control_focus_handle(cx),
                body: control_focus_handle(cx),
                copy_path: control_focus_handle(cx),
            });
        self.lists.entry(key.clone()).or_default();
    }

    pub(super) fn forget_thread(&mut self, key: &WorkPanelThreadKey) {
        self.lists.remove(key);
        self.controls.remove(key);
    }

    pub(super) fn sync_lists(
        &mut self,
        key: &WorkPanelThreadKey,
        layout: DiffLayout,
        wrap_on: bool,
        row_count: usize,
        read_number: u64,
    ) {
        if let Some(lists) = self.lists.get_mut(key) {
            lists.sync(layout, wrap_on, row_count, read_number);
        }
    }

    pub(super) fn handlers_for(
        &self,
        key: &WorkPanelThreadKey,
        window: &Window,
        cx: &mut Context<MainWindow>,
    ) -> Option<FileDiffHandlers> {
        let controls = self.controls.get(key)?;
        let lists = self.lists.get(key)?.clone();
        Some(FileDiffHandlers {
            layout_click: make_diff_click(cx, MainWindow::toggle_work_panel_diff_layout),
            wrap_click: make_diff_click(cx, MainWindow::toggle_work_panel_diff_wrap),
            whitespace_click: make_diff_click(cx, MainWindow::toggle_work_panel_diff_whitespace),
            body_click: make_diff_click(cx, MainWindow::toggle_work_panel_diff_body),
            copy_path_click: make_diff_click(cx, MainWindow::copy_work_panel_diff_path),
            layout_focus: controls.layout.clone(),
            wrap_focus: controls.wrap.clone(),
            whitespace_focus: controls.whitespace.clone(),
            body_focus: controls.body.clone(),
            copy_path_focus: controls.copy_path.clone(),
            focus_origin: window_focus_origin(window, cx),
            lists,
        })
    }

    pub(super) fn focus_handles_for(&self, key: &WorkPanelThreadKey) -> Option<[FocusHandle; 5]> {
        let c = self.controls.get(key)?;
        Some([
            c.body.clone(),
            c.copy_path.clone(),
            c.layout.clone(),
            c.wrap.clone(),
            c.whitespace.clone(),
        ])
    }

    pub(super) fn has_focus(&self, key: &WorkPanelThreadKey, window: &Window) -> bool {
        self.controls.get(key).is_some_and(|c| {
            c.layout.is_focused(window)
                || c.wrap.is_focused(window)
                || c.whitespace.is_focused(window)
                || c.body.is_focused(window)
                || c.copy_path.is_focused(window)
        })
    }
}

fn make_diff_click(
    cx: &mut Context<MainWindow>,
    action: fn(&mut MainWindow, &mut Context<MainWindow>),
) -> DiffClick {
    let weak = cx.entity().downgrade();
    Rc::new(move |_event, _window, cx| {
        let updated = weak.update(cx, action);
        if updated.is_err() {
            // The window view is gone, so the control click does nothing.
        }
    })
}

impl MainWindow {
    pub(crate) fn install_timeline_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let timeline = self.timeline.clone();
        let timeline_answer = cx.subscribe(
            &timeline,
            |view, _timeline, event: &crate::approval_view::ApprovalAnswerStarted, cx| {
                view.on_other_approval_answer_started(&event.thread_id, &event.request_id, cx);
            },
        );
        self._subscriptions.push(timeline_answer);
        let timeline_events = cx.subscribe_in(
            &self.timeline,
            window,
            |this, _timeline, event: &TimelineEvent, window, cx| match event {
                TimelineEvent::OpenDiffFile(path) => {
                    this.open_work_panel_diff_file(path, window, cx);
                }
                TimelineEvent::OpenUrlFailed(reason) => {
                    this.push_notice(crate::url_opener::url_open_failed_notice(reason), cx);
                }
            },
        );
        self._subscriptions.push(timeline_events);
        let timeline_path = cx.subscribe_in(
            &timeline,
            window,
            |view, _timeline, event: &crate::timeline_view::OpenPathReference, window, cx| {
                view.open_work_panel_preview(&event.path, event.line, window, cx);
            },
        );
        self._subscriptions.push(timeline_path);
    }

    pub fn open_work_panel_diff_file(
        &mut self,
        file_path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.work_panel_has_project() {
            return;
        }
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let folder = self.diff_current_folder().unwrap_or_default();
        self.work_panel.model = self
            .work_panel
            .model
            .clone()
            .open_diff_file(&key, file_path, &folder);
        self.work_panel.diff.ensure_for_thread(&key, cx);
        self.work_panel.ensure_tab_focuses(cx);
        self.sync_work_panel_overlay(Some(&mut *window), cx);
        self.focus_work_panel_active_tab(window, cx);
        self.start_work_panel_diff_read(cx);
        cx.notify();
    }

    pub(super) fn start_work_panel_diff_read(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let Some(request) = self.work_panel.model.active_diff_read(&key) else {
            return;
        };
        let folder = self.diff_current_folder().unwrap_or_default();
        self.work_panel
            .model
            .set_diff_read_folder(&key, request.read_number, &folder);
        // Slice 1 passes no previous path (spec 16 B66).
        let started = crate::app_lifecycle::start_file_diff_read(
            cx,
            request.read_number,
            folder,
            request.request_path,
            None,
            request.ignore_white_space,
        );
        if !started {
            let err = FileDiffError {
                reason: REASON_DIFF_READ_FAILED.to_string(),
            };
            self.apply_work_panel_diff_outcome(
                request.read_number,
                FileDiffOutcome::Error(err),
                cx,
            );
        }
    }

    pub(crate) fn apply_file_diff_event(
        &mut self,
        read_id: u64,
        result: FileDiffReply,
        cx: &mut Context<Self>,
    ) {
        self.apply_work_panel_diff_result(read_id, result.0, cx);
    }

    pub fn apply_work_panel_diff_result(
        &mut self,
        read_id: u64,
        result: Result<FileDiffResult, ClientError>,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.work_panel.model.diff_read_target(read_id) else {
            return;
        };
        let Some(folder) = self.diff_folder_for_thread(&target.thread_key.thread_id) else {
            return;
        };
        if target.folder.as_deref() != Some(folder.as_str()) {
            return;
        }
        let outcome = match result {
            Ok(diff) => FileDiffOutcome::Result(diff),
            Err(error) => FileDiffOutcome::Error(file_diff_error_from_client_error(&error)),
        };
        self.apply_work_panel_diff_outcome(read_id, outcome, cx);
    }

    fn apply_work_panel_diff_outcome(
        &mut self,
        read_id: u64,
        outcome: FileDiffOutcome,
        cx: &mut Context<Self>,
    ) {
        let (model, applied) = self
            .work_panel
            .model
            .clone()
            .apply_diff_reply(read_id, outcome);
        self.work_panel.model = model;
        if let Some(a) = applied {
            self.work_panel.diff.sync_lists(
                &a.thread_key,
                a.layout,
                a.wrap_on,
                a.row_count,
                read_id,
            );
            cx.notify();
        }
    }

    pub(super) fn toggle_work_panel_diff_layout(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.current_work_panel_thread_key() {
            let sync = self.work_panel.model.toggle_active_diff_layout(&key);
            self.apply_diff_sync(&key, sync, cx);
        }
    }

    pub(super) fn toggle_work_panel_diff_wrap(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.current_work_panel_thread_key() {
            let sync = self.work_panel.model.toggle_active_diff_wrap(&key);
            self.apply_diff_sync(&key, sync, cx);
        }
    }

    fn apply_diff_sync(
        &mut self,
        key: &WorkPanelThreadKey,
        sync: Option<DiffListSync>,
        cx: &mut Context<Self>,
    ) {
        if let Some(s) = sync {
            self.work_panel
                .diff
                .sync_lists(key, s.layout, s.wrap_on, s.row_count, s.read_number);
            cx.notify();
        }
    }

    pub(super) fn toggle_work_panel_diff_whitespace(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let (next_model, request) = self
            .work_panel
            .model
            .clone()
            .toggle_active_diff_whitespace(&key);
        self.work_panel.model = next_model;
        if request.is_some() {
            self.start_work_panel_diff_read(cx);
        }
        cx.notify();
    }

    pub(super) fn toggle_work_panel_diff_body(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.current_work_panel_thread_key() {
            self.work_panel.model.toggle_active_diff_body(&key);
            cx.notify();
        }
    }

    pub(super) fn copy_work_panel_diff_path(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let os = self.work_panel_environment_os();
        let Some(path) = self
            .work_panel
            .model
            .active_diff_copy_path(&key, os.as_deref())
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(path));
        self.work_panel.model.mark_active_diff_copied(&key);
        self.schedule_diff_copy_expiry(key, cx);
        cx.notify();
    }

    fn schedule_diff_copy_expiry(&self, key: WorkPanelThreadKey, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DIFF_COPY_FEEDBACK).await;
            let updated = this.update(cx, |view, cx| {
                if view.work_panel.model.expire_active_diff_copied(&key) {
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The window is gone, so the copy feedback timer stops.
            }
        })
        .detach();
    }

    fn work_panel_environment_os(&self) -> Option<String> {
        let profile = &self.environment.parts()?.environment_profile;
        profile
            .get(PLATFORM_FIELD)?
            .get(OS_FIELD)?
            .as_str()
            .map(str::to_string)
    }

    fn diff_current_folder(&self) -> Option<String> {
        let key = self.current_work_panel_thread_key()?;
        self.diff_folder_for_thread(&key.thread_id)
    }

    fn diff_folder_for_thread(&self, thread_id: &str) -> Option<String> {
        let catalog = self.route_view().catalog();
        let thread = catalog.thread(thread_id)?;
        let project = catalog.project(&thread.project_id)?;
        Some(project.workspace_root.clone())
    }
}
