//! Work panel preview reads, clipboard, wrap and scroll handling.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, ClickEvent, ClipboardItem, Context, FocusHandle, ScrollHandle, Window, px};

use raktar_client::{ClientError, FileContentResult};

use crate::file_preview_model::{
    FilePreviewError, FilePreviewOutcome, FilePreviewText, REASON_FILE_ACCESS_FAILED,
    effective_marked_line, file_preview_error_from_client_error,
};
use crate::file_preview_view::{FilePreviewHandlers, preview_visible_rows, scroll_offset_for_line};
use crate::main_window::MainWindow;
use crate::work_panel_model::{WorkPanelTabKey, WorkPanelThreadKey};

const PREVIEW_COPY_FEEDBACK: Duration = Duration::from_secs(2);

struct FilePreviewControls {
    wrap: FocusHandle,
    copy: FocusHandle,
}

pub(super) struct FilePreviewRuntime {
    scrolls: BTreeMap<WorkPanelTabKey, ScrollHandle>,
    controls: BTreeMap<WorkPanelTabKey, FilePreviewControls>,
}

impl FilePreviewRuntime {
    pub(super) fn new() -> Self {
        Self {
            scrolls: BTreeMap::new(),
            controls: BTreeMap::new(),
        }
    }

    pub(super) fn ensure_for_keys(
        &mut self,
        keys: &[WorkPanelTabKey],
        cx: &mut Context<MainWindow>,
    ) {
        for key in keys {
            if !matches!(key, WorkPanelTabKey::Preview(_)) {
                continue;
            }
            self.controls
                .entry(key.clone())
                .or_insert_with(|| FilePreviewControls {
                    wrap: cx.focus_handle().tab_stop(true),
                    copy: cx.focus_handle().tab_stop(true),
                });
            self.scrolls.entry(key.clone()).or_default();
        }
    }

    pub(super) fn forget(&mut self, key: &WorkPanelTabKey) {
        self.scrolls.remove(key);
        self.controls.remove(key);
    }

    pub(super) fn scroll_for(&self, key: &WorkPanelTabKey) -> Option<ScrollHandle> {
        self.scrolls.get(key).cloned()
    }

    pub(super) fn handlers_for(
        &self,
        key: &WorkPanelTabKey,
        cx: &mut Context<MainWindow>,
    ) -> Option<FilePreviewHandlers> {
        let controls = self.controls.get(key)?;
        let scroll = self.scrolls.get(key)?.clone();
        let wrap_weak = cx.entity().downgrade();
        let copy_weak = cx.entity().downgrade();
        let scroll_weak = cx.entity().downgrade();
        let wrap_click = Rc::new(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = wrap_weak.update(cx, |view, cx| view.toggle_work_panel_preview_wrap(cx));
            },
        );
        let copy_click = Rc::new(
            move |_event: &ClickEvent, _window: &mut Window, cx: &mut App| {
                let _ = copy_weak.update(cx, |view, cx| view.copy_work_panel_preview_contents(cx));
            },
        );
        let scroll_notify = Rc::new(move |_window: &mut Window, cx: &mut App| {
            let _ = scroll_weak.update(cx, |_view, cx| cx.notify());
        });
        Some(FilePreviewHandlers {
            wrap_click,
            copy_click,
            wrap_focus: controls.wrap.clone(),
            copy_focus: controls.copy.clone(),
            scroll,
            scroll_notify,
        })
    }
}

impl MainWindow {
    pub(super) fn start_work_panel_preview_read(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let Some(request) = self.work_panel.model.active_preview_read(&key) else {
            return;
        };
        let folder = self.work_panel_project_folder().unwrap_or_default();
        let started = crate::app_lifecycle::start_file_content_read(
            cx,
            request.read_number,
            folder.clone(),
            request.file_path.clone(),
        );
        if !started {
            let error =
                FilePreviewError::new(REASON_FILE_ACCESS_FAILED, request.file_path, folder, None);
            self.apply_work_panel_preview_outcome(
                request.read_number,
                FilePreviewOutcome::Error(error),
                cx,
            );
        }
    }

    pub(super) fn refresh_work_panel_preview_read(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let next = self.work_panel.model.refresh_active_preview(&key);
        self.work_panel.model = next;
        self.start_work_panel_preview_read(cx);
    }

    pub(super) fn toggle_work_panel_preview_wrap(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        self.work_panel.model.toggle_active_preview_wrap(&key);
        cx.notify();
    }

    pub(super) fn copy_work_panel_preview_contents(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let Some(text) = self.work_panel.model.active_preview_copy_text(&key) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.work_panel.model.mark_active_preview_copied(&key);
        self.schedule_preview_copy_expiry(cx);
        cx.notify();
    }

    fn schedule_preview_copy_expiry(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_COPY_FEEDBACK).await;
            let updated = this.update(cx, |view, cx| {
                let Some(key) = view.current_work_panel_thread_key() else {
                    return;
                };
                if view.work_panel.model.expire_active_preview_copied(&key) {
                    cx.notify();
                }
            });
            if updated.is_err() {
                // The window is gone, so the copy feedback timer stops.
            }
        })
        .detach();
    }

    pub(crate) fn apply_file_content_event(
        &mut self,
        read_id: u64,
        result: Result<FileContentResult, ClientError>,
        cx: &mut Context<Self>,
    ) {
        self.apply_work_panel_preview_result(read_id, result, cx);
    }

    pub fn apply_work_panel_preview_result(
        &mut self,
        read_id: u64,
        result: Result<FileContentResult, ClientError>,
        cx: &mut Context<Self>,
    ) {
        let Some(file_path) = self.work_panel.model.preview_read_path(read_id) else {
            return;
        };
        let folder = self.work_panel_project_folder().unwrap_or_default();
        let outcome = match result {
            Ok(reply) => FilePreviewOutcome::Text(FilePreviewText::new(
                reply.contents,
                reply.size_in_bytes,
                reply.is_truncated,
            )),
            Err(error) => FilePreviewOutcome::Error(file_preview_error_from_client_error(
                &error, &file_path, &folder,
            )),
        };
        self.apply_work_panel_preview_outcome(read_id, outcome, cx);
    }

    fn apply_work_panel_preview_outcome(
        &mut self,
        read_id: u64,
        outcome: FilePreviewOutcome,
        cx: &mut Context<Self>,
    ) {
        let (model, applied) = self
            .work_panel
            .model
            .clone()
            .apply_preview_reply(read_id, outcome);
        self.work_panel.model = model;
        let Some(applied) = applied else {
            return;
        };
        if applied.pending_scroll
            && applied.has_text
            && let Some(marked) = effective_marked_line(applied.line_target, applied.line_count)
            && let Some(scroll) = self.work_panel.preview.scroll_for(&applied.tab_key)
        {
            let visible_rows = preview_visible_rows(scroll.bounds().size.height.as_f32());
            let offset = scroll_offset_for_line(marked, applied.line_count, visible_rows);
            scroll.set_offset(gpui::point(px(0.0), px(offset)));
        }
        cx.notify();
    }

    fn work_panel_project_folder(&self) -> Option<String> {
        let key: WorkPanelThreadKey = self.current_work_panel_thread_key()?;
        let catalog = self.route_view().catalog();
        let thread = catalog.thread(&key.thread_id)?;
        let project = catalog.project(&thread.project_id)?;
        Some(project.workspace_root.clone())
    }
}
