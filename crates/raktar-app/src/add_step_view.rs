//! GPUI dialog form of the add project step of spec 07 B41 to B50.

use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, KeyDownEvent, MouseButton,
    MouseDownEvent, PathPromptOptions, Render, Role, Stateful, Subscription, Window, div, px, rgb,
    rgba,
};

use crate::add_step_model::{
    AddStepEnvironment, AddStepEvent, AddStepModel, AddStepRefusal, FolderProbe, LocalFolderProbe,
    ProjectCreateCall, ProjectCreateOutcome, SubmitDecision, local_refusal_notice,
};
use crate::add_step_texts::{
    ADD_PROJECT_BUSY_LABEL, ADD_STEP_BACK_LABEL, ADD_STEP_FIELD_LABEL, ADD_STEP_FOLDER_LABEL,
    ADD_STEP_HEADING,
};
use crate::add_step_worker::{AddStepWorker, AddStepWorkerEvent};
use crate::app_log_writer::log_event;
use crate::catalog_data::ProjectRow;
use crate::client_ids::random_id_source;
use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, cycle_focus_handles, is_plain_tab_key,
    sync_focus_origin, window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::focus_return::FocusReturn;
use crate::open_parts_state::{CloseHandler, OpenPartsState, handle_escape_key};
use crate::project_path::PathPlatform;
use crate::route_view::Route;
use crate::text_field::{
    FieldMode, TextConfig, TextEvent, TextFieldProps, TextFieldView, TextKey, TextModel,
};
use crate::theme::{
    ADD_STEP_PANEL_WIDTH, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, MAIN_CONTENT_PADDING,
    OVERLAY_DIM_RGBA, Palette, TEXT_SIZE_BODY, TEXT_SIZE_HEADING, palette_for,
};
use raktar_client::ConnectionState;

pub const ADD_STEP_ROOT_ID: &str = "add-step";
pub const ADD_STEP_PANEL_ID: &str = "add-step-panel";
pub const ADD_STEP_BACK_ID: &str = "add-step-back";
pub const ADD_STEP_FOLDER_ID: &str = "add-step-folder-dialog";
pub const ADD_STEP_ADD_ID: &str = "add-step-add";
pub const ADD_STEP_CHECK_DELAY: Duration = Duration::from_millis(300);
const ADD_STEP_BORDER_WIDTH: f32 = 1.0;
const ADD_STEP_FIELD_MIN_WIDTH: f32 = 120.0;
const LOG_FOLDER_DIALOG_FAILED: &str = "folder_dialog_failed";
const LOG_REASON_FIELD: &str = "reason";
const LOG_REASON_UNAVAILABLE: &str = "unavailable";

#[derive(Debug, Clone)]
pub(crate) struct EnvironmentStamp {
    pub catalog_projects: Arc<Vec<ProjectRow>>,
    pub route: Route,
    pub connection_state: ConnectionState,
    pub identity: Option<String>,
}

impl PartialEq for EnvironmentStamp {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.catalog_projects, &other.catalog_projects)
            && self.route == other.route
            && self.connection_state == other.connection_state
            && self.identity == other.identity
    }
}

impl Eq for EnvironmentStamp {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderDialogOutcome {
    Chosen(String),
    Cancelled,
    Failed(String),
}

pub type FolderDialogCallback = Box<dyn FnOnce(FolderDialogOutcome, &mut Window, &mut App)>;

pub trait FolderDialogPort: 'static {
    fn pick_folder(
        &self,
        start_folder: String,
        window: &mut Window,
        cx: &mut Context<AddStepView>,
        on_result: FolderDialogCallback,
    );
}

pub struct GpuiFolderDialog;

impl FolderDialogPort for GpuiFolderDialog {
    fn pick_folder(
        &self,
        _start_folder: String,
        window: &mut Window,
        cx: &mut Context<AddStepView>,
        on_result: FolderDialogCallback,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |_this, cx| {
            let outcome = match receiver.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => FolderDialogOutcome::Chosen(path.to_string_lossy().into_owned()),
                    None => FolderDialogOutcome::Cancelled,
                },
                Ok(Ok(None)) => FolderDialogOutcome::Cancelled,
                Ok(Err(error)) => FolderDialogOutcome::Failed(error.to_string()),
                Err(_) => FolderDialogOutcome::Failed(
                    "the folder dialog closed without a result".to_string(),
                ),
            };
            let _ = cx.update(|window, cx| on_result(outcome, window, cx));
        })
        .detach();
    }
}

pub struct AddStepView {
    model: AddStepModel,
    open_parts: Entity<OpenPartsState>,
    part_id: String,
    field: Option<Entity<TextFieldView>>,
    field_subscription: Option<Subscription>,
    panel_focus: FocusHandle,
    back_focus: FocusHandle,
    folder_focus: FocusHandle,
    add_focus: FocusHandle,
    focus_return: FocusReturn,
    worker: AddStepWorker,
    call: Option<Arc<dyn ProjectCreateCall>>,
    probe: Arc<dyn FolderProbe>,
    dialog: Arc<dyn FolderDialogPort>,
    environment_stamp: Option<EnvironmentStamp>,
    field_width: f32,
    _release: Subscription,
}

impl EventEmitter<AddStepEvent> for AddStepView {}

impl AddStepView {
    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        let part_id = format!("add-step-{}", cx.entity_id().as_u64());
        let release_parts = open_parts.clone();
        let release_id = part_id.clone();
        let release = cx.on_release(move |_view, cx| {
            release_parts.update(cx, |state, _| state.close(&release_id));
        });
        Self {
            model: AddStepModel::new(AddStepEnvironment::new(PathPlatform::current())),
            open_parts,
            part_id,
            field: None,
            field_subscription: None,
            panel_focus: cx.focus_handle(),
            back_focus: control_focus_handle(cx),
            folder_focus: control_focus_handle(cx),
            add_focus: control_focus_handle(cx),
            focus_return: FocusReturn::new(),
            worker: AddStepWorker::new(),
            call: None,
            probe: Arc::new(LocalFolderProbe),
            dialog: Arc::new(GpuiFolderDialog),
            environment_stamp: None,
            field_width: 0.0,
            _release: release,
        }
    }

    pub fn model(&self) -> &AddStepModel {
        &self.model
    }

    pub fn is_open(&self) -> bool {
        self.model.is_open()
    }

    pub fn set_path_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.field.clone() else {
            return;
        };
        field.update(cx, |field, cx| field.set_value(text, window, cx));
        self.model = self.model.clone().set_path(text);
        self.schedule_check(cx);
        cx.notify();
    }

    pub fn set_call(&mut self, call: Arc<dyn ProjectCreateCall>) {
        self.call = Some(call);
    }

    pub fn call(&self) -> Option<Arc<dyn ProjectCreateCall>> {
        self.call.clone()
    }

    pub fn set_probe(&mut self, probe: Arc<dyn FolderProbe>) {
        self.probe = probe;
    }

    pub fn set_dialog(&mut self, dialog: Arc<dyn FolderDialogPort>) {
        self.dialog = dialog;
    }

    pub fn set_environment(&mut self, env: AddStepEnvironment) {
        self.model = self.model.clone().set_environment(env);
    }

    pub fn refresh_environment(&mut self, env: AddStepEnvironment) -> bool {
        if self.model.environment() == &env {
            return false;
        }
        self.model = self.model.clone().set_environment(env);
        true
    }

    pub(crate) fn environment_needs_refresh(&mut self, stamp: EnvironmentStamp) -> bool {
        if self.environment_stamp.as_ref() == Some(&stamp) {
            return false;
        }
        self.environment_stamp = Some(stamp);
        true
    }

    pub fn field_value(&self, cx: &App) -> String {
        self.field
            .as_ref()
            .map(|field| field.read(cx).value())
            .unwrap_or_default()
    }

    pub fn folder_field(&self) -> Option<Entity<TextFieldView>> {
        self.field.clone()
    }

    pub fn field_focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        self.field
            .as_ref()
            .map(|field| field.read(cx).focus_handle().clone())
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.is_open() {
            if let Some(field) = self.field.clone() {
                field.update(cx, |field, cx| field.focus(window, cx));
            }
            return;
        }
        self.focus_return.remember(window, cx);
        let field = match self.field.clone() {
            Some(field) => field,
            None => {
                let parts = self.open_parts.clone();
                let model = TextModel::new(TextConfig::single_line());
                let props =
                    TextFieldProps::new(ADD_STEP_FIELD_LABEL).width(ADD_STEP_FIELD_MIN_WIDTH);
                let field = cx.new(|cx| TextFieldView::new(window, cx, parts, model, props));
                let subscription = cx.subscribe_in(
                    &field,
                    window,
                    |this, field, event: &TextEvent, window, cx| {
                        this.on_field_event(field, event, window, cx);
                    },
                );
                self.field = Some(field.clone());
                self.field_subscription = Some(subscription);
                field
            }
        };
        field.update(cx, |field, cx| field.set_value("~", window, cx));
        let env = self.model.environment().clone();
        self.model = self.model.clone().open(env);
        let palette = palette_for(cx);
        self.sync_field_width(window, cx, palette);
        self.install_part(cx);
        field.update(cx, |field, cx| field.focus(window, cx));
        self.schedule_check(cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model.is_open() {
            return;
        }
        let restore = self.is_top(cx);
        self.model = self.model.clone().close();
        let part_id = self.part_id.clone();
        self.open_parts.update(cx, |state, _| state.close(&part_id));
        if restore {
            self.focus_return.restore(window, cx);
        }
        cx.notify();
    }

    pub fn poll(&mut self, cx: &mut Context<Self>) {
        let events = self.worker.drain();
        for event in events {
            match event {
                AddStepWorkerEvent::Check { revision, missing } => {
                    let next = self.model.clone().apply_check_result(revision, missing);
                    if next != self.model {
                        self.model = next;
                        cx.notify();
                    }
                }
            }
        }
    }

    pub fn apply_project_result(
        &mut self,
        command_id: &str,
        result: ProjectCreateOutcome,
        cx: &mut Context<Self>,
    ) {
        let (next, events) = self.model.clone().apply_create_result(command_id, result);
        self.model = next;
        if !self.model.is_open() {
            let part_id = self.part_id.clone();
            self.open_parts.update(cx, |state, _| state.close(&part_id));
        }
        for event in events {
            cx.emit(event);
        }
        cx.notify();
    }

    fn on_field_event(
        &mut self,
        field: &Entity<TextFieldView>,
        event: &TextEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextEvent::Changed => {
                let text = field.read_with(cx, |field, _| field.value());
                self.model = self.model.clone().set_path(&text);
                self.schedule_check(cx);
                cx.notify();
            }
            TextEvent::Key(key)
                if key.key == TextKey::Enter
                    && !key.shift
                    && !key.alt
                    && !key.repeat
                    && !key.composition_open =>
            {
                self.submit_typed(window, cx);
            }
            _ => {}
        }
    }

    fn schedule_check(&mut self, cx: &mut Context<Self>) {
        let revision = self.model.revision();
        let probe = self.probe.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ADD_STEP_CHECK_DELAY).await;
            let _ = this.update(cx, |view, _cx| {
                if let Some(path) = view.model.check_target(revision) {
                    view.worker.check(revision, path, probe);
                }
            });
        })
        .detach();
    }

    fn submit_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (next, decision) = self.model.clone().submit_typed(random_id_source);
        self.model = next;
        self.handle_decision(decision, window, cx);
    }

    fn submit_folder_chosen(&mut self, chosen: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (next, decision) = self
            .model
            .clone()
            .submit_folder_chosen(chosen, random_id_source);
        self.model = next;
        self.handle_decision(decision, window, cx);
    }

    fn handle_decision(
        &mut self,
        decision: SubmitDecision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match decision {
            SubmitDecision::None => {}
            SubmitDecision::Refused(refusal) => {
                cx.emit(AddStepEvent::Notice(local_refusal_notice(&refusal)));
                cx.notify();
            }
            SubmitDecision::ExistingProject { project_id } => {
                self.finish_closed(window, cx);
                cx.emit(AddStepEvent::ExistingProject { project_id });
            }
            SubmitDecision::Start(request) => {
                cx.emit(AddStepEvent::CreateProject(request));
                cx.notify();
            }
        }
    }

    fn finish_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let part_id = self.part_id.clone();
        self.open_parts.update(cx, |state, _| state.close(&part_id));
        self.focus_return.restore(window, cx);
        cx.notify();
    }

    fn open_folder_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (next, started) = self.model.clone().start_folder_dialog();
        if !started {
            return;
        }
        self.model = next;
        cx.notify();
        let start = self.model.folder_dialog_start();
        let weak = cx.entity().downgrade();
        let on_result: FolderDialogCallback = Box::new(move |outcome, window, cx| {
            let _ = weak.update(cx, |view, cx| view.on_dialog_outcome(outcome, window, cx));
        });
        self.dialog
            .clone()
            .pick_folder(start, window, cx, on_result);
    }

    fn on_dialog_outcome(
        &mut self,
        outcome: FolderDialogOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model = self.model.clone().finish_folder_dialog();
        match outcome {
            FolderDialogOutcome::Chosen(path) if self.model.is_open() => {
                self.submit_folder_chosen(&path, window, cx);
            }
            FolderDialogOutcome::Chosen(_) | FolderDialogOutcome::Cancelled => cx.notify(),
            FolderDialogOutcome::Failed(_message) => {
                log_event(
                    LOG_FOLDER_DIALOG_FAILED,
                    &[(LOG_REASON_FIELD, LOG_REASON_UNAVAILABLE)],
                );
                if self.model.is_open() {
                    cx.emit(AddStepEvent::Notice(local_refusal_notice(
                        &AddStepRefusal::DialogFailed,
                    )));
                }
                cx.notify();
            }
        }
    }

    fn install_part(&mut self, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let handler: CloseHandler = Box::new(move |window, cx| {
            let updated = weak.update(cx, |view, cx| view.close_from_state(window, cx));
            if updated.is_err() {
                // The view is gone, so no part is left to close.
            }
        });
        let part_id = self.part_id.clone();
        self.open_parts
            .update(cx, |state, _| state.open(part_id, handler));
    }

    fn close_from_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model.is_open() {
            return;
        }
        self.model = self.model.clone().close();
        self.focus_return.restore(window, cx);
        cx.notify();
    }

    fn is_top(&self, cx: &Context<Self>) -> bool {
        let part_id = self.part_id.clone();
        self.open_parts
            .read_with(cx, |state, _| state.top() == Some(part_id.as_str()))
    }

    fn sync_field_width(&mut self, window: &mut Window, cx: &mut Context<Self>, palette: Palette) {
        let Some(field) = self.field.clone() else {
            return;
        };
        let width = add_step_field_width(
            window,
            self.model.add_visible(),
            self.model.add_label(),
            crate::theme::text_font(cx),
            palette,
        );
        if (self.field_width - width).abs() < 0.5 {
            return;
        }
        self.field_width = width;
        field.update(cx, |field, cx| field.set_width(width, window, cx));
    }

    pub(crate) fn focus_fallback(&self, window: &mut Window, cx: &mut App) -> bool {
        if !self.model.is_open() {
            return false;
        }
        for handle in self.tab_focus_handles(cx) {
            if handle.is_rendered(window) {
                window.focus(&handle, cx);
                return true;
            }
        }
        if self.panel_focus.is_rendered(window) {
            window.focus(&self.panel_focus, cx);
            return true;
        }
        false
    }

    pub(crate) fn tab_focus_handles(&self, cx: &App) -> Vec<FocusHandle> {
        let mut handles = Vec::new();
        if let Some(field) = self.field.as_ref() {
            let field = field.read(cx);
            if field.mode() != FieldMode::Disabled {
                handles.push(field.focus_handle().clone());
            }
        }
        if self.model.add_enabled() {
            handles.push(self.add_focus.clone());
        }
        if self.model.folder_dialog_enabled() {
            handles.push(self.folder_focus.clone());
        }
        handles.push(self.back_focus.clone());
        handles
    }

    pub(crate) fn cycle_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.model.is_open() {
            return false;
        }
        cycle_focus_handles(&self.tab_focus_handles(cx), backwards, window, cx);
        true
    }

    fn on_capture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::text_field::text_field_composition_open(window, cx) {
            return;
        }
        if is_plain_tab_key(event) && self.cycle_tab(event.keystroke.modifiers.shift, window, cx) {
            cx.stop_propagation();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key.as_str() == "escape"
            && handle_escape_key(&self.open_parts, event, window, cx)
        {
            cx.stop_propagation();
        }
    }
}

impl Render for AddStepView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.model.is_open() {
            return div().into_any_element();
        }
        sync_focus_origin(window, cx);
        let palette = palette_for(cx);
        let origin = window_focus_origin(window, cx);
        self.sync_field_width(window, cx, palette);
        let panel = render_panel(self, palette, origin, cx);
        div()
            .id(ADD_STEP_ROOT_ID)
            .debug_selector(|| ADD_STEP_ROOT_ID.to_string())
            .occlude()
            .absolute()
            .size_full()
            .bg(rgba(OVERLAY_DIM_RGBA))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, window, cx| this.close(window, cx)),
            )
            .child(
                div()
                    .id(ADD_STEP_PANEL_ID)
                    .debug_selector(|| ADD_STEP_PANEL_ID.to_string())
                    .accessibility_id(ADD_STEP_PANEL_ID)
                    .role(Role::Dialog)
                    .aria_label(ADD_STEP_HEADING)
                    .occlude()
                    .track_focus(&self.panel_focus)
                    .capture_key_down(
                        cx.listener(|this, e: &KeyDownEvent, w, cx| this.on_capture_key(e, w, cx)),
                    )
                    .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| this.on_key(e, w, cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(panel),
            )
            .into_any_element()
    }
}

fn render_panel(
    view: &AddStepView,
    palette: Palette,
    origin: FocusOrigin,
    cx: &mut Context<AddStepView>,
) -> Div {
    let field_row = render_field_row(view, palette, origin, cx);
    let button_row = render_button_row(view, palette, origin, cx);
    let mut panel = div()
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .w(px(ADD_STEP_PANEL_WIDTH))
        .p(px(MAIN_CONTENT_PADDING))
        .bg(rgb(palette.panel))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_md()
        .text_color(rgb(palette.foreground))
        .child(
            div()
                .text_size(px(TEXT_SIZE_HEADING))
                .child(ADD_STEP_HEADING),
        )
        .child(field_row)
        .child(button_row);
    for note in view.model.notes() {
        panel = panel.child(
            crate::a11y_label::as_accessible_label(div().id(note), note.to_string())
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(palette.muted_foreground))
                .child(note),
        );
    }
    panel
}

fn render_field_row(
    view: &AddStepView,
    palette: Palette,
    origin: FocusOrigin,
    cx: &mut Context<AddStepView>,
) -> Div {
    let mut field_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(CONTENT_GAP))
        .w_full();
    if let Some(field) = view.field.clone() {
        field_row = field_row.child(field);
    }
    if view.model.add_visible() {
        field_row = field_row.child(control_button(
            palette,
            origin,
            ADD_STEP_ADD_ID,
            view.model.add_label(),
            view.model.disabled_reason().map(str::to_string),
            view.model.add_enabled(),
            &view.add_focus,
            cx.listener(|this, _: &ClickEvent, window, cx| this.submit_typed(window, cx)),
        ));
    }
    field_row
}

fn render_button_row(
    view: &AddStepView,
    palette: Palette,
    origin: FocusOrigin,
    cx: &mut Context<AddStepView>,
) -> Div {
    let folder_description = view
        .model
        .is_busy()
        .then(|| ADD_PROJECT_BUSY_LABEL.to_string());
    div()
        .flex()
        .flex_row()
        .gap(px(CONTENT_GAP))
        .child(control_button(
            palette,
            origin,
            ADD_STEP_FOLDER_ID,
            ADD_STEP_FOLDER_LABEL,
            folder_description,
            view.model.folder_dialog_enabled(),
            &view.folder_focus,
            cx.listener(|this, _: &ClickEvent, window, cx| this.open_folder_dialog(window, cx)),
        ))
        .child(control_button(
            palette,
            origin,
            ADD_STEP_BACK_ID,
            ADD_STEP_BACK_LABEL,
            None,
            true,
            &view.back_focus,
            cx.listener(|this, _: &ClickEvent, window, cx| this.close(window, cx)),
        ))
}

fn add_step_field_width(
    window: &Window,
    add_visible: bool,
    add_label: &str,
    font: gpui::Font,
    palette: Palette,
) -> f32 {
    let panel_inner =
        ADD_STEP_PANEL_WIDTH - 2.0 * MAIN_CONTENT_PADDING - 2.0 * ADD_STEP_BORDER_WIDTH;
    if !add_visible {
        return panel_inner;
    }
    let runs = [gpui::TextRun {
        len: add_label.len(),
        font,
        color: gpui::Hsla::from(rgb(palette.foreground)),
        background_color: None,
        underline: None,
        strikethrough: None,
    }];
    let layout = window
        .text_system()
        .layout_line(add_label, px(TEXT_SIZE_BODY), &runs, None);
    let button_width =
        layout.width.as_f32() + 2.0 * CONTROL_PADDING_X + 2.0 * ADD_STEP_BORDER_WIDTH;
    (panel_inner - CONTENT_GAP - button_width).max(ADD_STEP_FIELD_MIN_WIDTH)
}

#[allow(clippy::too_many_arguments)]
fn control_button(
    palette: Palette,
    origin: FocusOrigin,
    id: &'static str,
    label: &str,
    description: Option<String>,
    enabled: bool,
    focus: &FocusHandle,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .accessibility_id(id)
        .role(Role::Button)
        .aria_label(label.to_string())
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground));
    if enabled {
        if let Some(description) = description.as_ref() {
            button = button.aria_description(description.clone());
        }
        button = button.on_click(click);
    }
    let look = ControlLook::button(palette, origin, enabled).with_disabled_reason(description);
    apply_control_look(button, enabled.then_some(focus), look).child(label.to_string())
}
