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
    ARGUMENTS_ENTRY, DISPLAY_NAME_ENTRY, ENABLED_ENTRY, EXECUTABLE_ENTRY, RowScrollTarget,
    VARIABLES_ENTRY, add_control, argument_row_view, labeled_field, note_element, optional_note,
    plain_control, providers_body_layout, providers_header_row, providers_page_shell,
    providers_scroll_box, render_provider_record, render_reset_banner, section_setting_row,
    switch_setting_row, toggle_control, variable_controls_line, variable_row_marks,
};
pub use crate::providers_page_controls::{
    ROW_ARGUMENTS_ID, ROW_DISPLAY_NAME_ID, ROW_ENABLED_ID, ROW_EXECUTABLE_ID, ROW_VARIABLES_ID,
    SEARCH_ENTRIES,
};
use crate::providers_page_fields::{
    default_stored_settings, environment_name, local_session_environment, stored_and_record,
};
use crate::providers_page_layout::{content_width as page_content_width, record_below_form};
use crate::providers_texts as texts;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use crate::settings_reset_model::SettingsProblemBanner;
use crate::settings_scroll::PendingRowScroll;
use crate::text_field::{FieldMode, TextFieldView};
use crate::theme::{CONTENT_GAP, Theme};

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
    pending_scroll: PendingRowScroll,
    pub(crate) display_name: Option<FieldSlot>,
    pub(crate) executable: Option<FieldSlot>,
    pub(crate) arguments: HashMap<RowId, FieldSlot>,
    pub(crate) variable_names: HashMap<RowId, FieldSlot>,
    pub(crate) variable_values: HashMap<RowId, FieldSlot>,
    switch_focus: FocusHandle,
    check_focus: FocusHandle,
    reset_focus: FocusHandle,
    add_argument_focus: FocusHandle,
    add_variable_focus: FocusHandle,
    pub(crate) remove_argument_focus: HashMap<RowId, FocusHandle>,
    pub(crate) remove_variable_focus: HashMap<RowId, FocusHandle>,
    pub(crate) sensitive_focus: HashMap<RowId, FocusHandle>,
    reset_banner: Option<SettingsProblemBanner>,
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
            pending_scroll: PendingRowScroll::new(),
            display_name: None,
            executable: None,
            arguments: HashMap::new(),
            variable_names: HashMap::new(),
            variable_values: HashMap::new(),
            switch_focus: control_focus_handle(cx),
            check_focus: control_focus_handle(cx),
            reset_focus: control_focus_handle(cx),
            add_argument_focus: control_focus_handle(cx),
            add_variable_focus: control_focus_handle(cx),
            remove_argument_focus: HashMap::new(),
            remove_variable_focus: HashMap::new(),
            sensitive_focus: HashMap::new(),
            reset_banner: None,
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
        self.page_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        self.tick_generation = self.tick_generation.wrapping_add(1);
        self.apply_event_in_page(ProvidersEvent::Leave, cx);
        self.clear_fields();
        cx.notify();
    }

    pub(crate) fn set_pending_scroll(&mut self, pending: PendingRowScroll, cx: &mut App) {
        crate::settings_scroll::bind_bar_pending_clear(&self.page_bar, &pending, cx);
        self.pending_scroll = pending;
    }

    pub(crate) fn focus_target_for_row(&self, row_id: &str, cx: &App) -> Option<FocusHandle> {
        if !self.model.form_visible() || !self.model.editable() {
            return None;
        }
        match row_id {
            ROW_ENABLED_ID => Some(self.switch_focus.clone()),
            ROW_DISPLAY_NAME_ID => enabled_field_focus(self.display_name.as_ref(), cx),
            ROW_EXECUTABLE_ID => enabled_field_focus(self.executable.as_ref(), cx),
            ROW_ARGUMENTS_ID => Some(self.first_enabled_argument_focus(cx)),
            ROW_VARIABLES_ID => Some(self.first_enabled_variable_focus(cx)),
            _ => None,
        }
    }

    fn first_enabled_argument_focus(&self, cx: &App) -> FocusHandle {
        self.model
            .arguments()
            .first()
            .and_then(|row| enabled_field_focus(self.arguments.get(&row.id), cx))
            .unwrap_or_else(|| self.add_argument_focus.clone())
    }

    fn first_enabled_variable_focus(&self, cx: &App) -> FocusHandle {
        self.model
            .variables()
            .first()
            .and_then(|row| {
                enabled_field_focus(self.variable_names.get(&row.id), cx)
                    .or_else(|| enabled_field_focus(self.variable_values.get(&row.id), cx))
            })
            .unwrap_or_else(|| self.add_variable_focus.clone())
    }

    pub fn set_reset_banner(
        &mut self,
        banner: Option<SettingsProblemBanner>,
        cx: &mut Context<Self>,
    ) {
        if self.reset_banner != banner {
            self.reset_banner = banner;
            cx.notify();
        }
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
        if self
            .reset_banner
            .as_ref()
            .is_some_and(|banner| banner.show_reset_control)
        {
            stops.push(self.reset_focus.clone());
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
        let on_key = cx.listener(
            move |this: &mut ProvidersPage, event: &KeyDownEvent, window, cx| {
                if handle_scroll_key(&source, &bar, event, window, cx) {
                    this.pending_scroll.clear();
                    cx.stop_propagation();
                }
            },
        );
        providers_page_shell(PAGE_ID, content, self.page_bar.clone(), on_key)
    }
}

impl ProvidersPage {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport = window.viewport_size();
        let content_width = page_content_width(viewport.width.as_f32(), viewport.height.as_f32());
        self.sync_fields(window, cx, content_width);
        let theme = current_theme(cx);
        let origin = window_focus_origin(window, cx);
        let mut content = providers_scroll_box(&self.page_scroll, &theme)
            .on_scroll(cx.listener(|this, _, _, _| this.pending_scroll.clear()));
        if let Some(note) = self.model.connection_note() {
            content = content.child(note_element(theme.palette, CONNECTION_NOTE_ID, note, false));
        } else {
            content = content.child(self.render_header(&theme, origin, cx));
            if let Some(banner) = self.reset_banner.as_ref() {
                let click = cx.listener(|_this: &mut ProvidersPage, _: &ClickEvent, _w, cx| {
                    cx.emit(ProviderAction::RequestSettingsReset);
                });
                content = content.child(render_reset_banner(
                    &theme,
                    banner,
                    &self.reset_focus,
                    origin,
                    click,
                ));
            }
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
        providers_header_row(
            theme.palette,
            button,
            self.model.checked_text(jiff::Timestamp::now()),
        )
    }

    fn render_body(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
        content_width: f32,
    ) -> AnyElement {
        let stacked = record_below_form(content_width);
        let form = self.render_form(theme, origin, cx, stacked);
        let record =
            render_provider_record(theme, self.model.agent_name(), self.model.record(), stacked);
        providers_body_layout(form, record, stacked)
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
        let target = self.scroll_target();
        form.child(self.render_name_row(theme))
            .child(section_setting_row(
                theme,
                ARGUMENTS_ENTRY,
                target,
                self.render_arguments(theme, origin, cx),
            ))
            .child(section_setting_row(
                theme,
                VARIABLES_ENTRY,
                self.scroll_target(),
                self.render_variables(theme, origin, cx),
            ))
            .into_any_element()
    }

    fn render_name_row(&self, theme: &Theme) -> Div {
        let mut name_row = div().flex().flex_row().gap(px(CONTENT_GAP));
        if let Some(slot) = self.display_name.as_ref() {
            name_row = name_row.child(labeled_field(
                theme,
                DISPLAY_NAME_ENTRY,
                self.scroll_target(),
                slot.entity.clone(),
            ));
        }
        if let Some(slot) = self.executable.as_ref() {
            name_row = name_row.child(labeled_field(
                theme,
                EXECUTABLE_ENTRY,
                self.scroll_target(),
                slot.entity.clone(),
            ));
        }
        name_row
    }

    fn scroll_target(&self) -> RowScrollTarget<'_> {
        RowScrollTarget {
            scroll: &self.page_scroll,
            bar: &self.page_bar,
            pending: &self.pending_scroll,
        }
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
        switch_setting_row(theme, ENABLED_ENTRY, self.scroll_target(), toggle)
    }

    fn render_arguments(
        &self,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut column = div().flex().flex_col().gap(px(CONTENT_GAP));
        for row in self.model.arguments() {
            let id = row.id;
            let click = cx.listener(
                move |this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
                    this.dispatch(ProvidersEvent::ArgumentRemoved(id), cx);
                },
            );
            let field = self.arguments.get(&id).map(|slot| slot.entity.clone());
            let focus = self
                .remove_argument_focus
                .get(&id)
                .unwrap_or(&self.switch_focus);
            column = column.child(argument_row_view(
                theme.palette,
                id,
                field,
                self.model.editable(),
                focus,
                origin,
                click,
            ));
        }
        let add_click = cx.listener(|this: &mut ProvidersPage, _: &ClickEvent, _window, cx| {
            this.dispatch(ProvidersEvent::ArgumentAdded, cx);
        });
        column = column.child(add_control(
            theme.palette,
            "providers-add-argument",
            texts::ADD_ARGUMENT_LABEL,
            self.model.editable(),
            &self.add_argument_focus,
            origin,
            add_click,
        ));
        optional_note(
            column,
            theme.palette,
            "providers-argument-note",
            self.model.argument_note(),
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
        column = column.child(add_control(
            theme.palette,
            "providers-add-variable",
            texts::ADD_VARIABLE_LABEL,
            self.model.editable(),
            &self.add_variable_focus,
            origin,
            add_click,
        ));
        optional_note(
            column,
            theme.palette,
            "providers-variable-note",
            self.model.variable_note(),
        )
        .into_any_element()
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
        let column = div()
            .flex()
            .flex_col()
            .gap(px(CONTENT_GAP))
            .child(self.render_variable_controls(theme, row, editable, locked, origin, cx));
        variable_row_marks(column, theme.palette, row).into_any_element()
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
        variable_controls_line(
            self.variable_names.get(&id).map(|s| s.entity.clone()),
            self.variable_values.get(&id).map(|s| s.entity.clone()),
            sensitive,
            remove,
        )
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
}

fn enabled_field_focus(slot: Option<&FieldSlot>, cx: &App) -> Option<FocusHandle> {
    let field = slot?.entity.read(cx);
    if field.mode() == FieldMode::Disabled {
        return None;
    }
    Some(field.focus_handle().clone())
}

fn push_enabled_field(stops: &mut Vec<FocusHandle>, slot: Option<&FieldSlot>, cx: &App) {
    if let Some(handle) = enabled_field_focus(slot, cx) {
        stops.push(handle);
    }
}
