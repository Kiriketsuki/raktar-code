//! GPUI providers page of spec 15 B200 to B237 and E28.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, IntoElement,
    KeyDownEvent, Render, Role, ScrollHandle, Subscription, Window, div, px,
};
use raktar_client::ConnectionState;

use crate::catalog_data::ThreadRow;
use crate::client_ids::random_id_source;
use crate::control_look::{
    control_focus_handle, record_pending_check_return, restore_pending_focus_if_returned,
    sync_focus_origin, window_focus_origin,
};
use crate::control_look_rule::FocusOrigin;
use crate::environment_data::EnvironmentViewData;
use crate::main_window::current_theme;
use crate::open_parts_state::OpenPartsState;
use crate::providers_form_model::{
    ProviderAction, ProviderEnvironment, ProvidersEvent, ProvidersFormModel,
};
use crate::providers_form_rows::{RowId, VariableRow, variable_identity_locked};
use crate::providers_page_controls::{
    label_element, labeled_field, note_element, plain_control, record_field, record_line,
    section_heading, toggle_control,
};
use crate::providers_page_fields::{
    default_stored_settings, environment_name, local_session_environment, stored_and_record,
};
use crate::providers_page_layout::{content_width as page_content_width, record_below_form};
use crate::providers_texts as texts;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use crate::settings_controls::render_page_heading;
use crate::settings_texts;
use crate::text_field::{FieldMode, TextFieldView};
use crate::theme::{CONTENT_GAP, PROVIDERS_RECORD_WIDTH, SETTINGS_CONTENT_PADDING, Theme};

const PAGE_ID: &str = "settings-page-providers";
const CONNECTION_NOTE_ID: &str = "providers-note-connection";
const RUNS_NOTE_ID: &str = "providers-note-runs";
const READ_ONLY_NOTE_ID: &str = "providers-note-read-only";
const TICK_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldKind {
    DisplayName,
    Executable,
    Argument(RowId),
    VariableName(RowId),
    VariableValue(RowId),
}

pub(crate) struct FieldSlot {
    pub(crate) entity: Entity<TextFieldView>,
    pub(crate) _subscription: Subscription,
}

pub struct ProvidersPage {
    pub(crate) model: ProvidersFormModel,
    open: bool,
    pub(crate) open_parts: Entity<OpenPartsState>,
    page_scroll: ScrollHandle,
    page_bar: Entity<ScrollBarView>,
    pub(crate) display_name: Option<FieldSlot>,
    pub(crate) executable: Option<FieldSlot>,
    pub(crate) arguments: HashMap<RowId, FieldSlot>,
    pub(crate) variable_names: HashMap<RowId, FieldSlot>,
    pub(crate) variable_values: HashMap<RowId, FieldSlot>,
    switch_focus: FocusHandle,
    check_focus: FocusHandle,
    add_argument_focus: FocusHandle,
    add_variable_focus: FocusHandle,
    pub(crate) remove_argument_focus: HashMap<RowId, FocusHandle>,
    pub(crate) remove_variable_focus: HashMap<RowId, FocusHandle>,
    pub(crate) sensitive_focus: HashMap<RowId, FocusHandle>,
    last_environment: Option<EnvironmentViewData>,
    last_threads: Option<Arc<Vec<ThreadRow>>>,
    last_connected: Option<bool>,
    last_name: Option<String>,
    tick_generation: u64,
}

impl EventEmitter<ProviderAction> for ProvidersPage {}

impl ProvidersPage {
    pub fn executable_field(&self) -> Option<Entity<TextFieldView>> {
        self.executable.as_ref().map(|slot| slot.entity.clone())
    }

    pub fn new(cx: &mut Context<Self>, open_parts: Entity<OpenPartsState>) -> Self {
        let model = ProvidersFormModel::new(
            default_stored_settings(),
            None,
            ProviderEnvironment::default(),
            0,
        );
        let owner = cx.entity_id();
        let page_scroll = ScrollHandle::new();
        let page_bar = ScrollBarView::spawn(
            ScrollSource::Handle(page_scroll.clone()),
            "scroll-bar-providers-page",
            owner,
            cx,
        );
        Self {
            model,
            open: false,
            open_parts,
            page_scroll,
            page_bar,
            display_name: None,
            executable: None,
            arguments: HashMap::new(),
            variable_names: HashMap::new(),
            variable_values: HashMap::new(),
            switch_focus: control_focus_handle(cx),
            check_focus: control_focus_handle(cx),
            add_argument_focus: control_focus_handle(cx),
            add_variable_focus: control_focus_handle(cx),
            remove_argument_focus: HashMap::new(),
            remove_variable_focus: HashMap::new(),
            sensitive_focus: HashMap::new(),
            last_environment: None,
            last_threads: None,
            last_connected: None,
            last_name: None,
            tick_generation: 0,
        }
    }

    pub fn model(&self) -> &ProvidersFormModel {
        &self.model
    }

    pub fn environment(&self) -> &ProviderEnvironment {
        self.model.environment()
    }

    pub fn open_page(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        self.tick_generation = self.tick_generation.wrapping_add(1);
        self.apply_event_in_page(ProvidersEvent::Open, cx);
        self.schedule_tick(cx);
        cx.notify();
    }

    pub fn leave_page(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        let bar = self.page_bar.clone();
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        self.tick_generation = self.tick_generation.wrapping_add(1);
        self.apply_event_in_page(ProvidersEvent::Leave, cx);
        self.clear_fields();
        cx.notify();
    }

    pub fn apply_from_main(&mut self, event: ProvidersEvent, cx: &mut Context<Self>) {
        self.apply_event_in_page(event, cx);
    }

    pub fn sync_from_main(
        &mut self,
        environment: &EnvironmentViewData,
        threads: &Arc<Vec<ThreadRow>>,
        connection: ConnectionState,
        cx: &mut Context<Self>,
    ) {
        let events = self.sync_events(environment, threads, connection);
        for event in events {
            self.apply_event_in_page(event, cx);
        }
    }

    fn sync_events(
        &mut self,
        environment: &EnvironmentViewData,
        threads: &Arc<Vec<ThreadRow>>,
        connection: ConnectionState,
    ) -> Vec<ProvidersEvent> {
        let mut events = Vec::new();
        let connected = connection == ConnectionState::Connected;
        let name = environment_name(environment);
        if self.last_connected != Some(connected)
            || self.last_name.as_deref() != Some(name.as_str())
        {
            events.push(ProvidersEvent::Environment(local_session_environment(
                connected,
                name.clone(),
            )));
            self.last_connected = Some(connected);
            self.last_name = Some(name);
        }
        if self.last_environment.as_ref() != Some(environment) {
            if let Some(parts) = environment.parts() {
                let (stored, record) = stored_and_record(parts);
                events.push(ProvidersEvent::StoredSettings(stored));
                events.push(ProvidersEvent::Record(record));
            }
            self.last_environment = Some(environment.clone());
        }
        if self
            .last_threads
            .as_ref()
            .is_none_or(|previous| !Arc::ptr_eq(previous, threads))
        {
            events.push(ProvidersEvent::Catalog(Arc::clone(threads)));
            self.last_threads = Some(Arc::clone(threads));
        }
        events
    }

    fn apply_event_in_page(&mut self, event: ProvidersEvent, cx: &mut Context<Self>) {
        let mut source = random_id_source;
        let actions = self.model.apply_in_place(event, &mut source);
        for action in actions {
            cx.emit(action);
        }
        cx.notify();
    }

    pub(crate) fn dispatch(&mut self, event: ProvidersEvent, cx: &mut Context<Self>) {
        self.apply_event_in_page(event, cx);
    }

    fn toggle_sensitive(&mut self, id: RowId, cx: &mut Context<Self>) {
        if let Some(row) = self.model.variables().iter().find(|row| row.id == id) {
            let next = !row.sensitive;
            self.dispatch(ProvidersEvent::VariableSensitiveToggled(id, next), cx);
        }
    }

    fn clear_fields(&mut self) {
        self.display_name = None;
        self.executable = None;
        self.arguments.clear();
        self.variable_names.clear();
        self.variable_values.clear();
        self.remove_argument_focus.clear();
        self.remove_variable_focus.clear();
        self.sensitive_focus.clear();
    }

    fn schedule_tick(&mut self, cx: &mut Context<Self>) {
        let generation = self.tick_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TICK_INTERVAL).await;
            let _ = this.update(cx, |page, cx| {
                if page.open && page.tick_generation == generation {
                    cx.notify();
                    page.schedule_tick(cx);
                }
            });
        })
        .detach();
    }

    pub fn tab_stops(&self, cx: &App) -> Vec<FocusHandle> {
        let mut stops = Vec::new();
        if !self.model.form_visible() {
            return stops;
        }
        let editable = self.model.editable();
        if self.model.check_enabled() {
            stops.push(self.check_focus.clone());
        }
        if editable {
            stops.push(self.switch_focus.clone());
        }
        push_enabled_field(&mut stops, self.display_name.as_ref(), cx);
        push_enabled_field(&mut stops, self.executable.as_ref(), cx);
        for row in self.model.arguments() {
            push_enabled_field(&mut stops, self.arguments.get(&row.id), cx);
            if editable && let Some(handle) = self.remove_argument_focus.get(&row.id) {
                stops.push(handle.clone());
            }
        }
        if editable {
            stops.push(self.add_argument_focus.clone());
        }
        self.push_variable_tab_stops(&mut stops, editable, cx);
        if editable {
            stops.push(self.add_variable_focus.clone());
        }
        stops
    }

    fn push_variable_tab_stops(&self, stops: &mut Vec<FocusHandle>, editable: bool, cx: &App) {
        for row in self.model.variables() {
            push_enabled_field(stops, self.variable_names.get(&row.id), cx);
            push_enabled_field(stops, self.variable_values.get(&row.id), cx);
            if editable
                && !variable_identity_locked(row)
                && let Some(handle) = self.sensitive_focus.get(&row.id)
            {
                stops.push(handle.clone());
            }
            if editable && let Some(handle) = self.remove_variable_focus.get(&row.id) {
                stops.push(handle.clone());
            }
        }
    }
}

impl Render for ProvidersPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.check_focus.is_focused(window) && !self.model.check_enabled() {
            record_pending_check_return(self.check_focus.clone(), window, cx);
        }
        sync_focus_origin(window, cx);
        window.defer(cx, |window, cx| {
            let _ = restore_pending_focus_if_returned(window, cx);
        });
        let content = self.render_content(window, cx);
        let source = ScrollSource::Handle(self.page_scroll.clone());
        let bar = self.page_bar.clone();
        div()
            .id(PAGE_ID)
            .debug_selector(|| PAGE_ID.to_string())
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .on_key_down(cx.listener(
                move |_this: &mut ProvidersPage, event: &KeyDownEvent, window, cx| {
                    if handle_scroll_key(&source, &bar, event, window, cx) {
                        cx.stop_propagation();
                    }
                },
            ))
            .child(content)
            .child(self.page_bar.clone())
            .into_any_element()
    }
}

impl ProvidersPage {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport = window.viewport_size();
        let content_width = page_content_width(viewport.width.as_f32(), viewport.height.as_f32());
        self.sync_fields(window, cx, content_width);
        let theme = current_theme(cx);
        let origin = window_focus_origin(window, cx);
        let mut content = div()
            .id("providers-scroll-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&self.page_scroll)
            .gap(px(CONTENT_GAP))
            .px(px(SETTINGS_CONTENT_PADDING))
            .py(px(CONTENT_GAP))
            .child(render_page_heading(
                &theme,
                settings_texts::PAGE_PROVIDERS_TITLE,
            ));
        if let Some(note) = self.model.connection_note() {
            content = content.child(note_element(theme.palette, CONNECTION_NOTE_ID, note, false));
        } else {
            content = content.child(self.render_header(&theme, origin, cx));
            if let Some(note) = self.model.runs_note() {
                content = content.child(note_element(theme.palette, RUNS_NOTE_ID, note, false));
            }
            if let Some(note) = self.model.read_only_note() {
                content = content.child(note_element(
                    theme.palette,
                    READ_ONLY_NOTE_ID,
                    note.to_string(),
                    false,
                ));
            }
            content = content.child(self.render_body(&theme, origin, cx, content_width));
        }
        content.into_any_element()
    }
    fn render_header(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let enabled = self.model.check_enabled();
        let label = self.model.check_label().to_string();
        let aria_label = if self.model.check_running() {
            label.clone()
        } else {
            texts::CHECK_ARIA_LABEL.to_string()
        };
        let click = cx.listener(|this: &mut ProvidersPage, _: &ClickEvent, window, cx| {
            let had_focus = this.check_focus.is_focused(window);
            this.dispatch(ProvidersEvent::CheckPressed, cx);
            if had_focus && !this.model.check_enabled() {
                record_pending_check_return(this.check_focus.clone(), window, cx);
            }
        });
        let button = plain_control(
            theme.palette,
            "providers-check".to_string(),
            label,
            aria_label,
            enabled,
            &self.check_focus,
            origin,
            click,
        );
        let time = note_element(
            theme.palette,
            "providers-note-check-time".to_string(),
            self.model.checked_text(jiff::Timestamp::now()),
            false,
        );
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(CONTENT_GAP))
            .child(button)
            .child(time)
            .into_any_element()
    }

    fn render_body(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
        content_width: f32,
    ) -> AnyElement {
        let stacked = record_below_form(content_width);
        let mut body = div().flex().gap(px(CONTENT_GAP));
        body = if stacked {
            body.flex_col()
        } else {
            body.flex_row().items_start()
        };
        body.child(self.render_form(theme, origin, cx, stacked))
            .child(self.render_record(theme, stacked))
            .into_any_element()
    }

    fn render_form(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
        stacked: bool,
    ) -> AnyElement {
        let mut form = div()
            .flex()
            .flex_col()
            .min_w(px(0.0))
            .gap(px(CONTENT_GAP))
            .child(self.render_switch_row(theme, origin, cx));
        form = if stacked {
            form.w_full()
        } else {
            form.flex_1()
        };
        let mut name_row = div().flex().flex_row().gap(px(CONTENT_GAP));
        if let Some(slot) = self.display_name.as_ref() {
            name_row = name_row.child(labeled_field(
                theme,
                texts::DISPLAY_NAME_LABEL,
                slot.entity.clone(),
            ));
        }
        if let Some(slot) = self.executable.as_ref() {
            name_row = name_row.child(labeled_field(
                theme,
                texts::EXECUTABLE_LABEL,
                slot.entity.clone(),
            ));
        }
        form = form
            .child(name_row)
            .child(section_heading(theme, texts::ARGUMENTS_LABEL))
            .child(self.render_arguments(theme, origin, cx))
            .child(section_heading(theme, texts::VARIABLES_LABEL))
            .child(self.render_variables(theme, origin, cx));
        form.into_any_element()
    }

    fn render_switch_row(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let on = self.model.draft().enabled;
        let label = if on {
            texts::ENABLED_ON
        } else {
            texts::ENABLED_OFF
        };
        let click = cx.listener(|this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
            let next = !this.model.draft().enabled;
            this.dispatch(ProvidersEvent::SwitchToggled(next), cx);
        });
        let toggle = toggle_control(
            theme.palette,
            "providers-enabled".to_string(),
            label.to_string(),
            texts::ENABLED_LABEL.to_string(),
            on,
            Role::Switch,
            self.model.editable(),
            &self.switch_focus,
            origin,
            click,
        );
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(CONTENT_GAP))
            .child(label_element(theme.palette, texts::ENABLED_LABEL))
            .child(toggle)
            .into_any_element()
    }

    fn render_arguments(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut column = div().flex().flex_col().gap(px(CONTENT_GAP));
        for row in self.model.arguments() {
            column = column.child(self.render_argument_row(theme, row.id, origin, cx));
        }
        column = column.child(self.render_add_argument(theme, origin, cx));
        if let Some(note) = self.model.argument_note() {
            column = column.child(note_element(
                theme.palette,
                "providers-argument-note".to_string(),
                note.to_string(),
                true,
            ));
        }
        column.into_any_element()
    }

    fn render_argument_row(
        &self,
        theme: &Theme,
        id: RowId,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = self
            .arguments
            .get(&id)
            .map(|slot| slot.entity.clone())
            .into_iter();
        let remove_click = cx.listener(
            move |this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
                this.dispatch(ProvidersEvent::ArgumentRemoved(id), cx);
            },
        );
        let remove = plain_control(
            theme.palette,
            format!("providers-remove-argument-{id}"),
            texts::REMOVE_LABEL.to_string(),
            texts::REMOVE_ARGUMENT_LABEL.to_string(),
            self.model.editable(),
            self.remove_argument_focus
                .get(&id)
                .unwrap_or(&self.switch_focus),
            origin,
            remove_click,
        );
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(CONTENT_GAP))
            .children(field)
            .child(remove)
            .into_any_element()
    }

    fn render_add_argument(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let add_click = cx.listener(|this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
            this.dispatch(ProvidersEvent::ArgumentAdded, cx);
        });
        plain_control(
            theme.palette,
            "providers-add-argument".to_string(),
            texts::ADD_ARGUMENT_LABEL.to_string(),
            texts::ADD_ARGUMENT_LABEL.to_string(),
            self.model.editable(),
            &self.add_argument_focus,
            origin,
            add_click,
        )
        .into_any_element()
    }

    fn render_variables(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut column = div().flex().flex_col().gap(px(CONTENT_GAP));
        for row in self.model.variables() {
            column = column.child(self.render_variable_row(theme, row, origin, cx));
        }
        let add_click = cx.listener(|this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
            this.dispatch(ProvidersEvent::VariableAdded, cx);
        });
        column = column.child(plain_control(
            theme.palette,
            "providers-add-variable".to_string(),
            texts::ADD_VARIABLE_LABEL.to_string(),
            texts::ADD_VARIABLE_LABEL.to_string(),
            self.model.editable(),
            &self.add_variable_focus,
            origin,
            add_click,
        ));
        if let Some(note) = self.model.variable_note() {
            column = column.child(note_element(
                theme.palette,
                "providers-variable-note".to_string(),
                note.to_string(),
                true,
            ));
        }
        column.into_any_element()
    }

    fn render_variable_row(
        &self,
        theme: &Theme,
        row: &VariableRow,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editable = self.model.editable();
        let locked = variable_identity_locked(row);
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(CONTENT_GAP))
            .child(self.render_variable_controls(theme, row, editable, locked, origin, cx));
        if row.redacted && row.value.is_empty() {
            column = column.child(note_element(
                theme.palette,
                format!("providers-redacted-mark-{}", row.id),
                texts::REDACTED_MARK.to_string(),
                false,
            ));
        }
        if let Some(issue) = row.name_mark {
            column = column.child(note_element(
                theme.palette,
                format!("providers-name-mark-{}", row.id),
                texts::variable_name_mark_text(issue).to_string(),
                true,
            ));
        }
        column.into_any_element()
    }

    fn render_variable_controls(
        &self,
        theme: &Theme,
        row: &VariableRow,
        editable: bool,
        locked: bool,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = row.id;
        let remove_click = cx.listener(
            move |this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
                this.dispatch(ProvidersEvent::VariableRemoved(id), cx);
            },
        );
        let sensitive = self.render_variable_sensitive(theme, row, editable, locked, origin, cx);
        let remove = plain_control(
            theme.palette,
            format!("providers-remove-variable-{id}"),
            texts::REMOVE_LABEL.to_string(),
            texts::REMOVE_VARIABLE_LABEL.to_string(),
            editable,
            self.remove_variable_focus
                .get(&id)
                .unwrap_or(&self.switch_focus),
            origin,
            remove_click,
        );
        let mut line = div().flex().flex_row().items_center().gap(px(CONTENT_GAP));
        line = line
            .children(self.variable_names.get(&id).map(|s| s.entity.clone()))
            .children(self.variable_values.get(&id).map(|s| s.entity.clone()));
        line.child(sensitive).child(remove)
    }

    fn render_variable_sensitive(
        &self,
        theme: &Theme,
        row: &VariableRow,
        editable: bool,
        locked: bool,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = row.id;
        let click = cx.listener(
            move |this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
                this.toggle_sensitive(id, cx);
            },
        );
        toggle_control(
            theme.palette,
            format!("providers-variable-sensitive-{id}"),
            texts::VARIABLE_SENSITIVE_LABEL.to_string(),
            texts::VARIABLE_SENSITIVE_LABEL.to_string(),
            row.sensitive,
            Role::CheckBox,
            editable && !locked,
            self.sensitive_focus.get(&id).unwrap_or(&self.switch_focus),
            origin,
            click,
        )
        .into_any_element()
    }

    fn render_record(&self, theme: &Theme, stacked: bool) -> AnyElement {
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(CONTENT_GAP))
            .child(section_heading(theme, texts::RECORD_HEADING))
            .child(record_line(theme, self.model.agent_name()));
        column = if stacked {
            column.w_full()
        } else {
            column.w(px(PROVIDERS_RECORD_WIDTH)).flex_none()
        };
        if let Some(record) = self.model.record() {
            column = column.child(record_field(
                theme,
                texts::RECORD_STATE_LABEL,
                texts::record_state_text(record),
            ));
            if let Some(msg) = record.message.as_deref().filter(|text| !text.is_empty()) {
                column = column.child(record_field(theme, texts::RECORD_MESSAGE_LABEL, msg));
            }
            if let Some(ver) = record.version.as_deref() {
                column = column.child(record_field(theme, texts::RECORD_VERSION_LABEL, ver));
            }
            column = column.child(record_field(
                theme,
                texts::RECORD_SIGN_IN_LABEL,
                texts::sign_in_text(record.sign_in_status),
            ));
        } else {
            column = column.child(note_element(
                theme.palette,
                "providers-note-record-empty".to_string(),
                texts::RECORD_EMPTY.to_string(),
                false,
            ));
        }
        column.into_any_element()
    }
}

fn push_enabled_field(stops: &mut Vec<FocusHandle>, slot: Option<&FieldSlot>, cx: &App) {
    if let Some(field) = slot.map(|s| s.entity.read(cx))
        && field.mode() != FieldMode::Disabled
    {
        stops.push(field.focus_handle().clone());
    }
}
