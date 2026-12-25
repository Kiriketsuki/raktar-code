//! Work panel preview reads, clipboard, wrap and scroll handling.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Bounds, ClickEvent, ClipboardItem, Context, FocusHandle, Pixels, Point, Window};

use raktar_client::{ClientError, FileContentResult};

use crate::file_preview_model::{
    FilePreviewError, FilePreviewOutcome, FilePreviewText, REASON_FILE_ACCESS_FAILED,
    effective_marked_line, file_preview_error_from_client_error,
};
use crate::file_preview_selection::{PreviewPoint, drag_scroll_delta};
use crate::file_preview_view::{
    FilePreviewHandlers, FilePreviewLists, PreviewBoolAction, PreviewPointPress,
    PreviewPointerMove, PreviewPositionPress, PreviewUnitAction,
};
use crate::main_window::MainWindow;
use crate::shell_runner::FileContentReply;
use crate::work_panel_model::{WorkPanelTabKey, WorkPanelThreadKey};

const PREVIEW_COPY_FEEDBACK: Duration = Duration::from_secs(2);
const ZERO_SCROLL_DELTA: f32 = 0.0;

struct FilePreviewControls {
    wrap: FocusHandle,
    copy: FocusHandle,
    text: FocusHandle,
}

#[derive(Clone, PartialEq, Eq)]
struct PreviewFront {
    thread_key: WorkPanelThreadKey,
    folder: Option<String>,
}

pub(super) struct FilePreviewRuntime {
    lists: BTreeMap<WorkPanelTabKey, FilePreviewLists>,
    controls: BTreeMap<WorkPanelTabKey, FilePreviewControls>,
    front: Option<PreviewFront>,
}

impl FilePreviewRuntime {
    pub(super) fn new() -> Self {
        Self {
            lists: BTreeMap::new(),
            controls: BTreeMap::new(),
            front: None,
        }
    }

    fn note_front(
        &mut self,
        thread_key: Option<&WorkPanelThreadKey>,
        folder: Option<&str>,
    ) -> bool {
        let next = thread_key.map(|thread_key| PreviewFront {
            thread_key: thread_key.clone(),
            folder: folder.map(str::to_string),
        });
        let changed = self.front != next;
        self.front = next;
        changed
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
                    wrap: crate::control_look::control_focus_handle(cx),
                    copy: crate::control_look::control_focus_handle(cx),
                    text: cx.focus_handle(),
                });
            self.lists.entry(key.clone()).or_default();
        }
    }

    pub(super) fn forget(&mut self, key: &WorkPanelTabKey) {
        self.lists.remove(key);
        self.controls.remove(key);
    }

    pub(super) fn clear_all_drag_pointers(&self) {
        for lists in self.lists.values() {
            lists.visible_layouts().borrow_mut().set_drag_pointer(None);
        }
    }

    pub(super) fn focus_handles_for(
        &self,
        key: &WorkPanelTabKey,
    ) -> Option<(FocusHandle, FocusHandle)> {
        let controls = self.controls.get(key)?;
        Some((controls.wrap.clone(), controls.copy.clone()))
    }

    pub(super) fn has_focus(&self, key: &WorkPanelTabKey, window: &Window) -> bool {
        self.controls.get(key).is_some_and(|c| {
            c.wrap.is_focused(window) || c.copy.is_focused(window) || c.text.is_focused(window)
        })
    }

    pub(super) fn text_focus_for(&self, key: &WorkPanelTabKey) -> Option<FocusHandle> {
        self.controls.get(key).map(|c| c.text.clone())
    }

    pub(super) fn lists_for(&self, key: &WorkPanelTabKey) -> Option<FilePreviewLists> {
        self.lists.get(key).cloned()
    }

    pub(super) fn sync_lists(
        &mut self,
        key: &WorkPanelTabKey,
        wrap_on: bool,
        line_count: usize,
        read_number: u64,
    ) {
        if let Some(lists) = self.lists.get_mut(key) {
            lists.sync(wrap_on, line_count, read_number);
        }
    }

    pub(super) fn scroll_to_line(
        &self,
        key: &WorkPanelTabKey,
        wrap_on: bool,
        marked_line: u32,
        line_count: usize,
    ) {
        if let Some(lists) = self.lists.get(key) {
            lists.scroll_to_line(wrap_on, marked_line, line_count);
        }
    }

    pub(super) fn handlers_for(
        &self,
        key: &WorkPanelTabKey,
        cx: &mut Context<MainWindow>,
    ) -> Option<FilePreviewHandlers> {
        let controls = self.controls.get(key)?;
        let lists = self.lists.get(key)?.clone();
        let wrap_weak = cx.entity().downgrade();
        let copy_weak = cx.entity().downgrade();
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
        let selection_callbacks = preview_selection_callbacks(cx);
        Some(FilePreviewHandlers {
            wrap_click,
            copy_click,
            wrap_focus: controls.wrap.clone(),
            copy_focus: controls.copy.clone(),
            text_focus: controls.text.clone(),
            lists,
            on_line_mouse_down: selection_callbacks.on_line_mouse_down,
            on_area_mouse_down: selection_callbacks.on_area_mouse_down,
            on_drag_move: selection_callbacks.on_drag_move,
            on_drag_end: selection_callbacks.on_drag_end,
            on_prepainted: selection_callbacks.on_prepainted,
            on_copy_selection: selection_callbacks.on_copy_selection,
            on_select_all: selection_callbacks.on_select_all,
        })
    }
}

struct PreviewSelectionCallbacks {
    on_line_mouse_down: PreviewPointPress,
    on_area_mouse_down: PreviewPositionPress,
    on_drag_move: PreviewPointerMove,
    on_drag_end: PreviewUnitAction,
    on_prepainted: PreviewUnitAction,
    on_copy_selection: PreviewBoolAction,
    on_select_all: PreviewUnitAction,
}

fn preview_selection_callbacks(cx: &mut Context<MainWindow>) -> PreviewSelectionCallbacks {
    let weak = cx.entity().downgrade();
    let (on_line_mouse_down, on_area_mouse_down, on_drag_move) =
        preview_pointer_callbacks(weak.clone());
    let end_weak = weak.clone();
    let prepaint_weak = weak.clone();
    let copy_weak = weak.clone();
    let all_weak = weak;
    PreviewSelectionCallbacks {
        on_line_mouse_down,
        on_area_mouse_down,
        on_drag_move,
        on_drag_end: Rc::new(move |_window, cx| {
            let _ = end_weak.update(cx, |view, cx| view.finish_work_panel_preview_selection(cx));
        }),
        on_prepainted: Rc::new(move |window, cx| {
            let _ = prepaint_weak.update(cx, |view, cx| {
                view.step_work_panel_preview_drag_scroll(window, cx);
            });
        }),
        on_copy_selection: Rc::new(move |_window, cx| {
            copy_weak
                .update(cx, |view, cx| view.copy_work_panel_preview_selection(cx))
                .unwrap_or(false)
        }),
        on_select_all: Rc::new(move |_window, cx| {
            let _ = all_weak.update(cx, |view, cx| view.select_all_work_panel_preview(cx));
        }),
    }
}

fn preview_pointer_callbacks(
    weak: gpui::WeakEntity<MainWindow>,
) -> (PreviewPointPress, PreviewPositionPress, PreviewPointerMove) {
    let down_weak = weak.clone();
    let area_weak = weak.clone();
    let on_line_mouse_down: PreviewPointPress = Rc::new(
        move |point: PreviewPoint,
              click_count: usize,
              extend: bool,
              window: &mut Window,
              cx: &mut App| {
            let _ = down_weak.update(cx, |view, cx| {
                view.begin_work_panel_preview_selection(point, click_count, extend, window, cx);
            });
        },
    );
    let on_area_mouse_down: PreviewPositionPress = Rc::new(
        move |position: Point<Pixels>,
              click_count: usize,
              extend: bool,
              window: &mut Window,
              cx: &mut App| {
            let _ = area_weak.update(cx, |view, cx| {
                view.begin_work_panel_preview_selection_at(
                    position,
                    click_count,
                    extend,
                    window,
                    cx,
                );
            });
        },
    );
    let on_drag_move: PreviewPointerMove = Rc::new(
        move |position: Point<Pixels>, window: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| {
                view.drag_work_panel_preview_selection(position, window, cx);
            });
        },
    );
    (on_line_mouse_down, on_area_mouse_down, on_drag_move)
}

impl MainWindow {
    pub(super) fn mark_work_panel_front_context(&mut self) {
        let key = self.current_work_panel_thread_key();
        let folder = self.current_work_panel_folder();
        self.work_panel
            .preview
            .note_front(key.as_ref(), folder.as_deref());
    }

    pub(super) fn refresh_work_panel_preview_on_front_change(&mut self, cx: &mut Context<Self>) {
        let key = self.current_work_panel_thread_key();
        let folder = self.current_work_panel_folder();
        if !self
            .work_panel
            .preview
            .note_front(key.as_ref(), folder.as_deref())
        {
            return;
        }
        self.cancel_work_panel_preview_drag(cx);
        if key.is_none() {
            return;
        }
        if !self.work_panel_has_project() {
            return;
        }
        let state = self.current_work_panel_state();
        if !state.is_open()
            || state
                .active_tab()
                .and_then(|tab| tab.file_preview())
                .is_none()
        {
            return;
        }
        self.refresh_work_panel_preview_read(cx);
    }

    pub(super) fn start_work_panel_preview_read(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let Some(request) = self.work_panel.model.active_preview_read(&key) else {
            return;
        };
        let folder = self.current_work_panel_folder().unwrap_or_default();
        self.work_panel
            .model
            .set_preview_read_folder(&key, request.read_number, &folder);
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
        let state = self.current_work_panel_state();
        if let Some(tab) = state.active_tab() {
            let tab_key = tab.key();
            if let Some(preview) = tab.file_preview() {
                let line_count = preview.text.as_ref().map_or(0, |text| text.line_count());
                self.work_panel.preview.sync_lists(
                    &tab_key,
                    preview.wrap_on,
                    line_count,
                    preview.read_number,
                );
            }
        }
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
        result: FileContentReply,
        cx: &mut Context<Self>,
    ) {
        self.apply_work_panel_preview_result(read_id, result.0, cx);
    }

    pub fn apply_work_panel_preview_result(
        &mut self,
        read_id: u64,
        result: Result<FileContentResult, ClientError>,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.work_panel.model.preview_read_target(read_id) else {
            return;
        };
        let Some(current_key) = self.current_work_panel_thread_key() else {
            return;
        };
        if target.thread_key != current_key {
            return;
        }
        let folder = self
            .work_panel_folder_for_thread(&target.thread_key.thread_id)
            .unwrap_or_default();
        if target.folder.as_deref() != Some(folder.as_str()) {
            return;
        }
        let outcome = match result {
            Ok(reply) => FilePreviewOutcome::Text(FilePreviewText::new(
                reply.contents,
                reply.size_in_bytes,
                reply.is_truncated,
            )),
            Err(error) => FilePreviewOutcome::Error(file_preview_error_from_client_error(
                &error,
                &target.file_path,
                &folder,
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
        let line_count = if applied.has_text {
            applied.line_count
        } else {
            0
        };
        self.work_panel
            .preview
            .sync_lists(&applied.tab_key, applied.wrap_on, line_count, read_id);
        if applied.pending_scroll
            && applied.has_text
            && let Some(marked) = effective_marked_line(applied.line_target, applied.line_count)
        {
            self.work_panel.preview.scroll_to_line(
                &applied.tab_key,
                applied.wrap_on,
                marked,
                applied.line_count,
            );
        }
        cx.notify();
    }

    fn current_work_panel_folder(&self) -> Option<String> {
        let key: WorkPanelThreadKey = self.current_work_panel_thread_key()?;
        self.work_panel_folder_for_thread(&key.thread_id)
    }

    fn work_panel_folder_for_thread(&self, thread_id: &str) -> Option<String> {
        let catalog = self.route_view().catalog();
        let thread = catalog.thread(thread_id)?;
        let project = catalog.project(&thread.project_id)?;
        Some(project.workspace_root.clone())
    }

    fn active_preview_tab_key(&self) -> Option<WorkPanelTabKey> {
        let state = self.current_work_panel_state();
        let tab = state.active_tab()?;
        tab.file_preview()?;
        Some(tab.key())
    }

    pub fn work_panel_preview_text_focus(&self) -> Option<FocusHandle> {
        let tab_key = self.active_preview_tab_key()?;
        self.work_panel.preview.text_focus_for(&tab_key)
    }

    pub fn preview_visible_line_bounds(&self, line_index: usize) -> Option<Bounds<Pixels>> {
        let tab_key = self.active_preview_tab_key()?;
        let lists = self.work_panel.preview.lists_for(&tab_key)?;
        lists.visible_layouts().borrow().line_bounds(line_index)
    }

    pub fn set_work_panel_preview_selection(
        &mut self,
        anchor: PreviewPoint,
        head: PreviewPoint,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        if self
            .work_panel
            .model
            .set_active_preview_selection(&key, anchor, head)
        {
            cx.notify();
        }
    }

    fn begin_work_panel_preview_selection(
        &mut self,
        point: PreviewPoint,
        click_count: usize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        if let Some(tab_key) = self.active_preview_tab_key() {
            if let Some(focus) = self.work_panel.preview.text_focus_for(&tab_key) {
                window.focus(&focus, cx);
            }
            if let Some(lists) = self.work_panel.preview.lists_for(&tab_key) {
                lists.cancel_pending_target();
                lists.visible_layouts().borrow_mut().set_drag_pointer(None);
            }
        }
        if self.work_panel.model.begin_active_preview_selection(
            &key,
            point,
            click_count.max(1),
            extend,
        ) {
            cx.notify();
        }
    }

    fn begin_work_panel_preview_selection_at(
        &mut self,
        position: Point<Pixels>,
        click_count: usize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab_key) = self.active_preview_tab_key() else {
            return;
        };
        let Some(lists) = self.work_panel.preview.lists_for(&tab_key) else {
            return;
        };
        let point = {
            let layouts = lists.visible_layouts().borrow();
            if !layouts.is_in_text_area(position) {
                return;
            }
            layouts.point_for_position(position)
        };
        if let Some(point) = point {
            self.begin_work_panel_preview_selection(point, click_count, extend, window, cx);
        }
    }

    fn drag_work_panel_preview_selection(
        &mut self,
        position: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_preview_drag_position(Some(position), cx);
    }

    fn step_work_panel_preview_drag_scroll(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_preview_drag_position(None, cx);
    }

    fn apply_preview_drag_position(
        &mut self,
        incoming: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        let Some(tab_key) = self.active_preview_tab_key() else {
            return;
        };
        let Some(lists) = self.work_panel.preview.lists_for(&tab_key) else {
            return;
        };
        if !self.work_panel.model.active_preview_is_dragging(&key) {
            lists.visible_layouts().borrow_mut().set_drag_pointer(None);
            return;
        }
        let Some((wrap_on, total_lines)) =
            self.work_panel.model.active_preview_wrap_and_lines(&key)
        else {
            return;
        };
        let Some((target, scroll_delta)) = resolve_drag_step(&lists, incoming, total_lines) else {
            return;
        };
        let mut changed = target.is_some_and(|point| {
            self.work_panel
                .model
                .drag_active_preview_selection(&key, point)
        });
        if scroll_delta != ZERO_SCROLL_DELTA && lists.scroll_vertical(wrap_on, scroll_delta) {
            lists
                .visible_layouts()
                .borrow_mut()
                .set_needs_post_scroll_sync(true);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn cancel_work_panel_preview_drag(&mut self, cx: &mut Context<Self>) {
        self.work_panel.preview.clear_all_drag_pointers();
        if self.work_panel.model.finish_all_preview_drags() {
            cx.notify();
        }
    }

    fn finish_work_panel_preview_selection(&mut self, cx: &mut Context<Self>) {
        self.cancel_work_panel_preview_drag(cx);
    }

    fn copy_work_panel_preview_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(key) = self.current_work_panel_thread_key() else {
            return false;
        };
        let Some(text) = self.work_panel.model.active_preview_selected_text(&key) else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    fn select_all_work_panel_preview(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_work_panel_thread_key() else {
            return;
        };
        if self.work_panel.model.select_all_active_preview(&key) {
            cx.notify();
        }
    }
}

fn resolve_drag_step(
    lists: &FilePreviewLists,
    incoming: Option<Point<Pixels>>,
    total_lines: usize,
) -> Option<(Option<PreviewPoint>, f32)> {
    let mut layouts = lists.visible_layouts().borrow_mut();
    let position = incoming.or_else(|| layouts.drag_pointer())?;
    if incoming.is_some() {
        layouts.set_drag_pointer(Some(position));
    }
    Some((
        layouts.point_for_position(position),
        edge_scroll_delta(&layouts, position, total_lines),
    ))
}

fn edge_scroll_delta(
    layouts: &crate::file_preview_geometry::VisiblePreviewLayouts,
    position: Point<Pixels>,
    total_lines: usize,
) -> f32 {
    let Some(viewport) = layouts.viewport() else {
        return ZERO_SCROLL_DELTA;
    };
    let delta = drag_scroll_delta(
        position.y.as_f32(),
        viewport.origin.y.as_f32(),
        viewport.bottom().as_f32(),
    );
    if delta != ZERO_SCROLL_DELTA && layouts.can_scroll_vertical(delta, total_lines) {
        delta
    } else {
        ZERO_SCROLL_DELTA
    }
}
