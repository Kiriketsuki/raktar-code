//! GPUI keyboard bindings page of spec 15 B31 to B38 and E3 to E22.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, EventEmitter, FocusHandle, IntoElement,
    KeyDownEvent, Render, Role, ScrollHandle, Stateful, Subscription, Window, div, point, px, rgb,
};
use raktar_client::ConnectionState;

use crate::a11y_label::as_accessible_label;
use crate::client_ids::random_id_source;
use crate::control_look::{
    ControlLook, apply_control_look, control_focus_handle, has_pending_focus_return_for,
    record_pending_check_return, restore_pending_focus_if_returned, sync_focus_origin,
    window_focus_origin, with_control_hint,
};
use crate::control_look_rule::FocusOrigin;
use crate::environment_bindings::parse_chord;
use crate::environment_data::EnvironmentViewData;
use crate::keyboard_bindings_model::{
    BindingRow, BindingRowId, KeyboardBindingsAction, KeyboardBindingsEnvironment,
    KeyboardBindingsEvent, KeyboardBindingsModel,
};
use crate::keyboard_bindings_recording::{RecordKeyInput, RecordModifiers};
use crate::keyboard_bindings_texts as texts;
use crate::main_window::{current_theme, heading_text};
use crate::providers_page_fields::environment_name;
use crate::scroll_bar_view::{ScrollBarView, ScrollSource, handle_scroll_key};
use crate::settings_controls::render_page_heading;
use crate::settings_model::SettingsPageId;
use crate::settings_scroll::{self, PendingRowScroll};
use crate::settings_texts;
use crate::shared_texts::DISABLED_DESCRIPTION;
use crate::theme::{
    COMPOSER_GAP, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, Palette,
    SETTINGS_CONTENT_PADDING, TEXT_SIZE_BODY, Theme,
};

pub const KEYBOARD_BINDINGS_PAGE_ID: &str = "settings-page-keyboard";
pub const KEYBOARD_BINDINGS_CONNECTION_NOTE_ID: &str = "keyboard-bindings-note-connection";
pub const KEYBOARD_BINDINGS_READ_ONLY_NOTE_ID: &str = "keyboard-bindings-note-read-only";
pub const KEYBOARD_BINDINGS_BUSY_NOTE_ID: &str = "keyboard-bindings-note-busy";
pub const KEYBOARD_BINDINGS_EMPTY_NOTE_ID: &str = "keyboard-bindings-note-empty";

const PAGE_SCROLL_BAR_ID: &str = "scroll-bar-keyboard-bindings-page";
const SCROLL_CONTENT_ID: &str = "keyboard-bindings-scroll-content";
const DESCRIPTION_NOTE_ID: &str = "keyboard-bindings-description";
const SECTION_HEADING_ID: &str = "keyboard-bindings-section-new-thread";
const CLEAR_HINT: &str = "Select to clear the shortcut";
const SAVE_HINT: &str = "Select to save the shortcut";
const RESET_HINT: &str = "Select to reset to the default shortcut";
const ROW_STEP_ONE: usize = 1;

pub use crate::keyboard_bindings_texts::{
    ROW_NEW_THREAD_ID, SEARCH_ENTRIES, binding_clear_id, binding_condition_id, binding_conflict_id,
    binding_record_id, binding_reset_id, binding_row_id, binding_save_id,
};

struct RowFocusHandles {
    record: FocusHandle,
    clear: FocusHandle,
    save: FocusHandle,
    reset: FocusHandle,
}

impl RowFocusHandles {
    fn new(cx: &mut Context<KeyboardBindingsPage>) -> Self {
        Self {
            record: control_focus_handle(cx),
            clear: control_focus_handle(cx),
            save: control_focus_handle(cx),
            reset: control_focus_handle(cx),
        }
    }
}

struct ButtonSpec<'a> {
    id: String,
    label: String,
    aria_label: String,
    hint: &'static str,
    border: u32,
    enabled: bool,
    focus: &'a FocusHandle,
    return_focus: Option<FocusHandle>,
    event: KeyboardBindingsEvent,
}

/// Settings page view for editing keyboard bindings.
pub struct KeyboardBindingsPage {
    model: KeyboardBindingsModel,
    open: bool,
    page_scroll: ScrollHandle,
    page_bar: Entity<ScrollBarView>,
    pending_scroll: PendingRowScroll,
    row_focus: HashMap<BindingRowId, RowFocusHandles>,
    record_blur_sub: Option<(BindingRowId, Subscription)>,
    pending_return_row: Option<(BindingRowId, String, FocusHandle)>,
    pending_focus_fallback: Option<(FocusHandle, FocusHandle)>,
    last_environment: Option<EnvironmentViewData>,
    last_connected: Option<bool>,
    last_name: Option<String>,
}

impl EventEmitter<KeyboardBindingsAction> for KeyboardBindingsPage {}

impl KeyboardBindingsPage {
    /// Create a closed keyboard bindings page with default state.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let model = KeyboardBindingsModel::new(None, KeyboardBindingsEnvironment::default());
        let page_scroll = ScrollHandle::new();
        let page_bar = ScrollBarView::spawn(
            ScrollSource::Handle(page_scroll.clone()),
            PAGE_SCROLL_BAR_ID,
            cx.entity_id(),
            cx,
        );
        let mut page = Self {
            model,
            open: false,
            page_scroll,
            page_bar,
            pending_scroll: PendingRowScroll::new(),
            row_focus: HashMap::new(),
            record_blur_sub: None,
            pending_return_row: None,
            pending_focus_fallback: None,
            last_environment: None,
            last_connected: None,
            last_name: None,
        };
        page.ensure_row_focus_handles(cx);
        page
    }

    pub fn model(&self) -> &KeyboardBindingsModel {
        &self.model
    }

    pub(crate) fn set_pending_scroll(&mut self, pending: PendingRowScroll, cx: &mut App) {
        settings_scroll::bind_bar_pending_clear(&self.page_bar, &pending, cx);
        self.pending_scroll = pending;
    }

    pub(crate) fn focus_target_for_row(&self, row_id: &str) -> Option<FocusHandle> {
        if row_id != ROW_NEW_THREAD_ID || !self.model.editable() {
            return None;
        }
        let first = self.model.rows().first()?;
        self.row_focus.get(&first.id).map(|h| h.record.clone())
    }

    pub fn is_recording(&self) -> bool {
        self.model.is_recording()
    }

    pub fn cancel_recording(&mut self, cx: &mut Context<Self>) {
        if self.model.is_recording() {
            self.apply_event(KeyboardBindingsEvent::CancelRecording, cx);
        }
    }

    pub fn open_page(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        self.apply_event(KeyboardBindingsEvent::Open, cx);
    }

    pub fn leave_page(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.pending_return_row = None;
        self.pending_focus_fallback = None;
        self.page_scroll.set_offset(point(px(0.0), px(0.0)));
        let bar = self.page_bar.clone();
        bar.update(cx, |bar, cx| bar.cancel_drag(cx));
        self.apply_event(KeyboardBindingsEvent::Leave, cx);
    }

    pub fn apply_from_main(&mut self, event: KeyboardBindingsEvent, cx: &mut Context<Self>) {
        self.apply_event(event, cx);
    }

    pub fn sync_from_main(
        &mut self,
        environment: &EnvironmentViewData,
        connection: ConnectionState,
        cx: &mut Context<Self>,
    ) {
        for event in self.sync_events(environment, connection) {
            self.apply_event(event, cx);
        }
    }

    pub fn handle_record_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.model.is_recording() {
            return false;
        }
        let modifiers = event.keystroke.modifiers;
        let has_cmd_mod = modifiers.control || modifiers.alt || modifiers.platform;
        let is_dead_key = event.keystroke.key.eq_ignore_ascii_case("dead")
            || (event.prefer_character_input && !has_cmd_mod);
        let composition_open = crate::text_field::text_field_composition_open(window, cx);
        let input = RecordKeyInput {
            key: event.keystroke.key.clone(),
            modifiers: RecordModifiers {
                control: modifiers.control,
                alt: modifiers.alt,
                shift: modifiers.shift,
                platform: modifiers.platform,
                function: modifiers.function,
            },
            is_held: crate::x11_held_key::key_event_is_held(event, window, cx),
            is_dead_key,
            composition_open,
        };
        self.apply_event(KeyboardBindingsEvent::RecordKey(input), cx);
        true
    }

    pub fn tab_stops(&self) -> Vec<FocusHandle> {
        let mut stops = Vec::new();
        if !self.model.editable() {
            return stops;
        }
        for row in self.model.rows() {
            let Some(handles) = self.row_focus.get(&row.id) else {
                continue;
            };
            stops.push(handles.record.clone());
            if !row.recording && !row.is_empty_chord() {
                stops.push(handles.clear.clone());
            }
            if self.model.row_can_save(row) {
                stops.push(handles.save.clone());
            }
            if self.model.row_can_reset(row) {
                stops.push(handles.reset.clone());
            }
        }
        stops
    }

    fn sync_events(
        &mut self,
        environment: &EnvironmentViewData,
        connection: ConnectionState,
    ) -> Vec<KeyboardBindingsEvent> {
        let mut events = Vec::new();
        let connected = connection == ConnectionState::Connected;
        let name = environment_name(environment);
        if self.last_connected != Some(connected)
            || self.last_name.as_deref() != Some(name.as_str())
        {
            let current = self.model.environment();
            events.push(KeyboardBindingsEvent::Environment(
                KeyboardBindingsEnvironment {
                    connected,
                    can_update: current.can_update,
                    environment_name: name.clone(),
                    platform: current.platform,
                },
            ));
            self.last_connected = Some(connected);
            self.last_name = Some(name);
        }
        if self.last_environment.as_ref() != Some(environment) {
            events.push(KeyboardBindingsEvent::ServerBindings(
                environment.keyboard_bindings().cloned(),
            ));
            self.last_environment = Some(environment.clone());
        }
        events
    }

    fn apply_event(&mut self, event: KeyboardBindingsEvent, cx: &mut Context<Self>) {
        let mut source = random_id_source;
        let actions = self.model.apply_in_place(event, &mut source);
        self.ensure_row_focus_handles(cx);
        if !self.model.is_recording() {
            self.record_blur_sub = None;
        }
        self.update_dedup_focus_fallback();
        for action in actions {
            cx.emit(action);
        }
        cx.notify();
    }

    fn arm_record_blur(
        &mut self,
        row_id: BindingRowId,
        handle: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sub = cx.on_blur(handle, window, move |this, _window, cx| {
            if this.model.recording_row_id() == Some(row_id) {
                this.cancel_recording(cx);
            }
        });
        self.record_blur_sub = Some((row_id, sub));
    }

    fn sync_record_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row_id) = self.model.recording_row_id() else {
            self.record_blur_sub = None;
            return;
        };
        if self.record_blur_sub.as_ref().map(|(id, _)| *id) == Some(row_id) {
            return;
        }
        if let Some(handle) = self.row_focus.get(&row_id).map(|h| h.record.clone()) {
            self.arm_record_blur(row_id, &handle, window, cx);
        }
    }

    fn remember_pending_return(&mut self, row_id: BindingRowId, target: FocusHandle) {
        if let Some(row) = self.model.row(row_id) {
            self.pending_return_row = Some((row_id, row.draft_chord.clone(), target));
        }
    }

    fn update_dedup_focus_fallback(&mut self) {
        if self.model.save_in_flight() {
            return;
        }
        let Some((old_id, chord, original)) = self.pending_return_row.take() else {
            return;
        };
        if self.row_focus.contains_key(&old_id) {
            return;
        }
        let target_chord = parse_chord(&chord);
        let fallback_row = self
            .model
            .rows()
            .iter()
            .find(|row| target_chord.is_some() && parse_chord(&row.stored.chord) == target_chord)
            .or_else(|| self.model.rows().first());
        if let Some(handle) = fallback_row
            .and_then(|row| self.row_focus.get(&row.id))
            .map(|handles| handles.record.clone())
        {
            self.pending_focus_fallback = Some((original, handle));
        }
    }

    fn ensure_row_focus_handles(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<BindingRowId> = self.model.rows().iter().map(|row| row.id).collect();
        self.row_focus.retain(|id, _| ids.contains(id));
        for id in ids {
            self.row_focus
                .entry(id)
                .or_insert_with(|| RowFocusHandles::new(cx));
        }
    }
}

impl Render for KeyboardBindingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_record_blur(window, cx);
        sync_focus_origin(window, cx);
        if let Some((original, fallback)) = self.pending_focus_fallback.take()
            && has_pending_focus_return_for(&original, window, cx)
        {
            record_pending_check_return(fallback, window, cx);
        }
        window.defer(cx, |window, cx| {
            let _ = restore_pending_focus_if_returned(window, cx);
        });
        let content = self.render_content(window, cx);
        let source = ScrollSource::Handle(self.page_scroll.clone());
        let bar = self.page_bar.clone();
        div()
            .id(KEYBOARD_BINDINGS_PAGE_ID)
            .debug_selector(|| KEYBOARD_BINDINGS_PAGE_ID.to_string())
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .on_scroll(cx.listener(|this, _, _, _| this.pending_scroll.clear()))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if handle_scroll_key(&source, &bar, event, window, cx) {
                    this.pending_scroll.clear();
                    cx.stop_propagation();
                }
            }))
            .child(content)
            .child(self.page_bar.clone())
            .into_any_element()
    }
}

impl KeyboardBindingsPage {
    fn render_content(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_row_focus_handles(cx);
        let theme = current_theme(cx);
        let origin = window_focus_origin(window, cx);
        let mut content = div()
            .id(SCROLL_CONTENT_ID)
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
                settings_texts::PAGE_KEYBOARD_TITLE,
            ))
            .child(note_label(
                DESCRIPTION_NOTE_ID,
                texts::PAGE_DESCRIPTION.to_string(),
                theme.palette.muted_foreground,
            ));
        content = self
            .append_status_note(content, &theme)
            .child(section_heading(&theme, texts::SECTION_NEW_THREAD));
        if self.model.rows().is_empty() {
            return content
                .child(
                    note_label(
                        KEYBOARD_BINDINGS_EMPTY_NOTE_ID,
                        texts::EMPTY_ROWS_NOTE.to_string(),
                        theme.palette.muted_foreground,
                    )
                    .relative()
                    .child(self.first_row_probe()),
                )
                .into_any_element();
        }
        for (index, row) in self.model.rows().iter().enumerate() {
            if let Some(element) = self.render_row(index, row, &theme, origin, cx) {
                content = content.child(element);
            }
        }
        content.into_any_element()
    }

    fn first_row_probe(&self) -> AnyElement {
        settings_scroll::row_scroll_probe(
            SettingsPageId::KeyboardBindings,
            ROW_NEW_THREAD_ID,
            self.page_scroll.clone(),
            self.page_bar.clone(),
            self.pending_scroll.clone(),
        )
    }

    fn append_status_note(&self, content: Stateful<Div>, theme: &Theme) -> Stateful<Div> {
        if let Some(note) = self.model.connection_note() {
            return content.child(note_label(
                KEYBOARD_BINDINGS_CONNECTION_NOTE_ID,
                note,
                theme.palette.muted_foreground,
            ));
        }
        if let Some(note) = self.model.read_only_note() {
            return content.child(note_label(
                KEYBOARD_BINDINGS_READ_ONLY_NOTE_ID,
                note.to_string(),
                theme.palette.muted_foreground,
            ));
        }
        if let Some(note) = self.model.busy_note() {
            return content.child(note_label(
                KEYBOARD_BINDINGS_BUSY_NOTE_ID,
                note.to_string(),
                theme.palette.muted_foreground,
            ));
        }
        content
    }

    fn render_row(
        &self,
        index: usize,
        row: &BindingRow,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let handles = self.row_focus.get(&row.id)?;
        let action_name = texts::action_label(&row.stored.action);
        let row_id = binding_row_id(index);
        let debug_id = row_id.clone();
        let controls =
            self.render_row_controls(index, row, action_name, handles, theme, origin, cx);
        let mut card = row_card(row_id, debug_id, theme).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(CONTENT_GAP))
                .child(row_summary(index, row, action_name, theme))
                .child(controls),
        );
        if index == 0 {
            card = card.relative().child(self.first_row_probe());
        }
        if let Some(conflict) = self.model.row_conflict(row) {
            let warning = conflict.warning_text(self.model.environment().platform);
            card = card.child(note_label(
                binding_conflict_id(index),
                warning,
                theme.palette.danger,
            ));
        }
        Some(card.into_any_element())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_row_controls(
        &self,
        index: usize,
        row: &BindingRow,
        action_name: &'static str,
        handles: &RowFocusHandles,
        theme: &Theme,
        origin: FocusOrigin,
        cx: &mut Context<Self>,
    ) -> Div {
        let specs = self.row_button_specs(index, row, action_name, handles, theme.palette);
        let mut bar = div().flex().flex_row().items_center().gap(px(CONTENT_GAP));
        for spec in specs {
            bar = bar.child(render_binding_button(theme.palette, origin, spec, cx));
        }
        bar
    }

    fn row_button_specs<'a>(
        &self,
        index: usize,
        row: &BindingRow,
        action_name: &'static str,
        handles: &'a RowFocusHandles,
        palette: Palette,
    ) -> Vec<ButtonSpec<'a>> {
        let number = index.saturating_add(ROW_STEP_ONE);
        let reset_label = self.model.row_reset_label(row.id);
        let mut specs = vec![
            self.record_spec(index, row, action_name, &handles.record, palette),
            self.action_spec(
                binding_clear_id(index),
                texts::CLEAR_LABEL,
                format!("Clear {action_name} shortcut {number}"),
                CLEAR_HINT,
                self.model.editable() && !row.recording && !row.is_empty_chord(),
                &handles.clear,
                &handles.record,
                palette,
                KeyboardBindingsEvent::ClearChord(row.id),
            ),
        ];
        if let Some(save) = self.save_button_spec(index, number, row, action_name, handles, palette)
        {
            specs.push(save);
        }
        specs.push(self.action_spec(
            binding_reset_id(index),
            reset_label,
            format!("{reset_label} {action_name} shortcut {number}"),
            RESET_HINT,
            self.model.row_can_reset(row),
            &handles.reset,
            &handles.record,
            palette,
            KeyboardBindingsEvent::ResetRow(row.id),
        ));
        specs
    }

    fn save_button_spec<'a>(
        &self,
        index: usize,
        number: usize,
        row: &BindingRow,
        action_name: &'static str,
        handles: &'a RowFocusHandles,
        palette: Palette,
    ) -> Option<ButtonSpec<'a>> {
        if !self.model.row_shows_save(row) {
            return None;
        }
        let label = self.model.row_save_label(row.id);
        Some(self.action_spec(
            binding_save_id(index),
            label,
            format!("{label} {action_name} shortcut {number}"),
            SAVE_HINT,
            self.model.row_can_save(row),
            &handles.save,
            &handles.record,
            palette,
            KeyboardBindingsEvent::SaveRow(row.id),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn action_spec<'a>(
        &self,
        id: String,
        label: &'static str,
        aria_label: String,
        hint: &'static str,
        enabled: bool,
        focus: &'a FocusHandle,
        return_to: &FocusHandle,
        palette: Palette,
        event: KeyboardBindingsEvent,
    ) -> ButtonSpec<'a> {
        ButtonSpec {
            id,
            label: label.to_string(),
            aria_label,
            hint,
            border: palette.border,
            enabled,
            focus,
            return_focus: Some(return_to.clone()),
            event,
        }
    }

    fn record_spec<'a>(
        &self,
        index: usize,
        row: &BindingRow,
        action_name: &'static str,
        focus: &'a FocusHandle,
        palette: Palette,
    ) -> ButtonSpec<'a> {
        let number = index.saturating_add(ROW_STEP_ONE);
        let text = if row.recording {
            texts::RECORD_PROMPT.to_string()
        } else {
            texts::chord_display_label(&row.draft_chord, self.model.environment().platform)
        };
        let border = if row.recording {
            palette.accent
        } else {
            palette.border
        };
        ButtonSpec {
            id: binding_record_id(index),
            label: text.clone(),
            aria_label: format!("{action_name} shortcut {number}: {text}"),
            hint: texts::RECORD_HINT,
            border,
            enabled: self.model.editable(),
            focus,
            return_focus: None,
            event: KeyboardBindingsEvent::StartRecording(row.id),
        }
    }
}

fn section_heading(theme: &Theme, title: &'static str) -> Stateful<Div> {
    div()
        .id(SECTION_HEADING_ID)
        .role(Role::Heading)
        .aria_label(title)
        .child(heading_text(theme, title))
}

fn row_summary(index: usize, row: &BindingRow, action_name: &'static str, theme: &Theme) -> Div {
    let condition = texts::condition_label(row.stored.condition.as_deref());
    div()
        .flex()
        .flex_col()
        .gap(px(COMPOSER_GAP))
        .child(note_label(
            format!("keyboard-binding-action-{index}"),
            action_name.to_string(),
            theme.palette.foreground,
        ))
        .child(note_label(
            binding_condition_id(index),
            condition,
            theme.palette.muted_foreground,
        ))
}

fn row_card(row_id: String, debug_id: String, theme: &Theme) -> Stateful<Div> {
    div()
        .id(row_id)
        .debug_selector(move || debug_id.clone())
        .flex()
        .flex_col()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
}

fn note_label(id: impl Into<String>, text: String, color: u32) -> Stateful<Div> {
    let id = id.into();
    let debug = id.clone();
    as_accessible_label(
        div().id(id).debug_selector(move || debug.clone()),
        text.clone(),
    )
    .text_size(px(TEXT_SIZE_BODY))
    .text_color(rgb(color))
    .child(text)
}

fn render_binding_button(
    palette: Palette,
    origin: FocusOrigin,
    spec: ButtonSpec<'_>,
    cx: &mut Context<KeyboardBindingsPage>,
) -> Stateful<Div> {
    let debug = spec.id.clone();
    let hint_id = spec.id.clone();
    let event = spec.event;
    let return_focus = spec.return_focus;
    let record_focus = spec.focus.clone();
    let mut button = div()
        .id(spec.id)
        .debug_selector(move || debug.clone())
        .role(Role::Button)
        .aria_label(spec.aria_label)
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(spec.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(palette.foreground))
        .child(spec.label);
    if spec.enabled {
        button = button.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            handle_binding_button_click(
                this,
                &event,
                &record_focus,
                return_focus.as_ref(),
                window,
                cx,
            );
        }));
    } else {
        button = button.aria_description(DISABLED_DESCRIPTION.to_string());
    }
    let button = with_control_hint(button, hint_id, spec.hint, Some(spec.focus), spec.enabled);
    apply_control_look(
        button,
        spec.enabled.then_some(spec.focus),
        ControlLook::button(palette, origin, spec.enabled),
    )
}

fn handle_binding_button_click(
    this: &mut KeyboardBindingsPage,
    event: &KeyboardBindingsEvent,
    record_focus: &FocusHandle,
    return_focus: Option<&FocusHandle>,
    window: &mut Window,
    cx: &mut Context<KeyboardBindingsPage>,
) {
    if let KeyboardBindingsEvent::StartRecording(row_id) = *event {
        window.focus(record_focus, cx);
        this.arm_record_blur(row_id, record_focus, window, cx);
    } else if let Some(target) = return_focus {
        match *event {
            KeyboardBindingsEvent::ClearChord(_) => window.focus(target, cx),
            KeyboardBindingsEvent::SaveRow(id) | KeyboardBindingsEvent::ResetRow(id) => {
                this.remember_pending_return(id, target.clone());
                record_pending_check_return(target.clone(), window, cx);
            }
            _ => {}
        }
    }
    this.apply_event(event.clone(), cx);
}
