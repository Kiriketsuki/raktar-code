//! GPUI rendering of the queued message list, controls and E19 notice.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, FocusHandle, InteractiveElement, Role, Stateful,
    StatefulInteractiveElement, WeakEntity, Window, div, px, rgb,
};

use crate::control_look::{ControlLook, apply_control_look, control_focus_handle};
use crate::control_look_rule::FocusOrigin;
use crate::home_view::ClickAction;
use crate::main_window::MainWindow;
use crate::notice_copy::{
    NOTICE_TEXT_MIN_WIDTH, NoticeCopyControlProps, SelectableNoticeTextActions,
    SelectableNoticeTextProps, render_notice_copy_control, render_selectable_notice_text,
};
use crate::queue_edit_model::{QueueEditButtonState, QueueEditNotice};
use crate::queue_model::QueuedMessageRow;
use crate::queue_texts;
use crate::stop_model::StopLine;
use crate::theme::{
    COMPOSER_ROW_HEIGHT, CONTENT_GAP, CONTROL_PADDING_X, CONTROL_PADDING_Y, TEXT_SIZE_BODY,
    TIMELINE_GAP, TIMELINE_MESSAGE_PADDING_X, TIMELINE_MESSAGE_PADDING_Y, Theme,
};
use crate::timeline_row_view::RenderContext;

const QUEUE_STACK_COLUMN_WIDTH: f32 = 480.0;
const EDIT_FOCUS_PREFIX: &str = "edit:";
const REMOVE_FOCUS_PREFIX: &str = "remove:";
const CANCEL_FOCUS_PREFIX: &str = "cancel:";
const TAIL_ID_PREFIX: &str = "tail:";
const TAIL_STOP_LINE_ID: &str = "tail:stop-line";
const TAIL_QUEUE_HEADER_ID: &str = "tail:queue-header";
const TAIL_QUEUE_ROW_PREFIX: &str = "tail:queue:";

pub(crate) fn is_tail_id(id: &str) -> bool {
    id.starts_with(TAIL_ID_PREFIX)
}

/// Plain snapshot passed from MainWindow to TimelineView for the timeline tail.
#[derive(Clone)]
pub(crate) struct TimelineTailUpdate {
    pub rows: Vec<QueuedMessageRow>,
    pub editing_run_id: Option<String>,
    pub updating: bool,
    pub send_in_progress: bool,
    pub removing: BTreeSet<String>,
    pub connected: bool,
    pub stop_line: Option<StopLine>,
    pub emergency_focus: Option<FocusHandle>,
    pub target: WeakEntity<MainWindow>,
}

#[derive(Default)]
pub(crate) struct TimelineTailData {
    pub rows: Vec<QueuedMessageRow>,
    pub editing_run_id: Option<String>,
    pub updating: bool,
    pub send_in_progress: bool,
    pub removing: BTreeSet<String>,
    pub connected: bool,
    pub stop_line: Option<StopLine>,
    pub emergency_focus: Option<FocusHandle>,
    pub target: Option<WeakEntity<MainWindow>>,
}

impl TimelineTailData {
    pub(crate) fn entry_count(&self) -> usize {
        if self.rows.is_empty() {
            return 0;
        }
        usize::from(self.stop_line.is_some()) + 1 + self.rows.len()
    }

    pub(crate) fn entry_id(&self, tail_index: usize) -> Option<String> {
        if self.rows.is_empty() {
            return None;
        }
        let has_stop = self.stop_line.is_some();
        if has_stop && tail_index == 0 {
            return Some(TAIL_STOP_LINE_ID.to_string());
        }
        let header_index = usize::from(has_stop);
        if tail_index == header_index {
            return Some(TAIL_QUEUE_HEADER_ID.to_string());
        }
        let row_index = tail_index.checked_sub(header_index + 1)?;
        self.rows
            .get(row_index)
            .map(|row| format!("{TAIL_QUEUE_ROW_PREFIX}{}", row.run_id))
    }

    pub(crate) fn entry_index(&self, id: &str) -> Option<usize> {
        if self.rows.is_empty() {
            return None;
        }
        let has_stop = self.stop_line.is_some();
        if id == TAIL_STOP_LINE_ID {
            return has_stop.then_some(0);
        }
        let header_index = usize::from(has_stop);
        if id == TAIL_QUEUE_HEADER_ID {
            return Some(header_index);
        }
        let run_id = id.strip_prefix(TAIL_QUEUE_ROW_PREFIX)?;
        let row_index = self.rows.iter().position(|row| row.run_id == run_id)?;
        Some(header_index + 1 + row_index)
    }
}

/// Queue tail state stored inside TimelineView without bloating timeline_view.rs.
#[derive(Default)]
pub(crate) struct TimelineTailState {
    pub(crate) data: Rc<RefCell<TimelineTailData>>,
    pub(crate) focus: Rc<RefCell<HashMap<String, FocusHandle>>>,
}

impl TimelineTailState {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn clear(&mut self) {
        *self.data.borrow_mut() = TimelineTailData::default();
        self.focus.borrow_mut().clear();
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.data.borrow().entry_count()
    }

    pub(crate) fn row_ids(&self) -> BTreeSet<String> {
        self.data
            .borrow()
            .rows
            .iter()
            .map(|row| row.run_id.clone())
            .collect()
    }

    pub(crate) fn entry_id(&self, tail_index: usize) -> Option<String> {
        self.data.borrow().entry_id(tail_index)
    }

    pub(crate) fn entry_index(&self, id: &str) -> Option<usize> {
        self.data.borrow().entry_index(id)
    }

    pub(crate) fn entry_ids_from(&self, start_tail_index: usize) -> Vec<String> {
        let data = self.data.borrow();
        let count = data.entry_count();
        (start_tail_index..count)
            .filter_map(|index| data.entry_id(index))
            .collect()
    }

    pub(crate) fn apply_update(&mut self, update: TimelineTailUpdate) -> bool {
        let stop_line = if update.rows.is_empty() {
            None
        } else {
            update.stop_line
        };
        let keep_runs: BTreeSet<String> =
            update.rows.iter().map(|row| row.run_id.clone()).collect();
        prune_queue_focus(&self.focus, &keep_runs);
        let mut data = self.data.borrow_mut();
        let changed = data.rows != update.rows
            || data.editing_run_id != update.editing_run_id
            || data.updating != update.updating
            || data.send_in_progress != update.send_in_progress
            || data.removing != update.removing
            || data.connected != update.connected
            || data.stop_line != stop_line
            || data.target.is_none();
        data.rows = update.rows;
        data.editing_run_id = update.editing_run_id;
        data.updating = update.updating;
        data.send_in_progress = update.send_in_progress;
        data.removing = update.removing;
        data.connected = update.connected;
        data.stop_line = stop_line;
        data.emergency_focus = update.emergency_focus;
        data.target = Some(update.target);
        changed
    }

    pub(crate) fn row_focus_handle(
        &self,
        run_id: &str,
        make: impl FnOnce() -> FocusHandle,
    ) -> FocusHandle {
        let is_editing = self.data.borrow().editing_run_id.as_deref() == Some(run_id);
        let key = if is_editing {
            format!("{CANCEL_FOCUS_PREFIX}{run_id}")
        } else {
            format!("{EDIT_FOCUS_PREFIX}{run_id}")
        };
        ensure_queue_focus(&self.focus, &key, make)
    }
}

/// Render one entry of the timeline tail (optional stop line, queue header, or queued row).
pub(crate) fn render_tail_entry(
    tail_index: usize,
    tail: &Rc<RefCell<TimelineTailData>>,
    focus_map: &Rc<RefCell<HashMap<String, FocusHandle>>>,
    context: &RenderContext,
    cx: &mut App,
) -> AnyElement {
    let data = tail.borrow();
    if data.rows.is_empty() {
        return div().into_any_element();
    }
    let has_stop = data.stop_line.is_some();
    if has_stop && tail_index == 0 {
        return render_tail_stop_line(&data, context);
    }
    let header_index = usize::from(has_stop);
    if tail_index == header_index {
        return render_queue_header(&context.theme, data.rows.len(), context.column_width);
    }
    let row_index = tail_index.saturating_sub(header_index + 1);
    let Some(row) = data.rows.get(row_index) else {
        return div().into_any_element();
    };
    let editing = data.editing_run_id.as_deref() == Some(row.run_id.as_str());
    let removing = data.removing.contains(&row.run_id);
    let state = QueueRowRenderState {
        editing,
        updating: data.updating,
        send_in_progress: data.send_in_progress,
        removing,
        connected: data.connected,
        column_width: context.column_width,
        origin: context.focus_origin,
        target: data.target.clone(),
    };
    render_queued_message_row(&context.theme, row, &state, focus_map, cx)
}

fn render_tail_stop_line(data: &TimelineTailData, context: &RenderContext) -> AnyElement {
    let Some(line) = data.stop_line.as_ref() else {
        return div().into_any_element();
    };
    let Some(focus) = data.emergency_focus.as_ref() else {
        return div().into_any_element();
    };
    let target = data.target.clone();
    let run_id = line.run_id.clone();
    crate::stop_line_view::render_stop_line(
        &context.theme,
        line,
        context.column_width,
        focus,
        context.focus_origin,
        move |_: &ClickEvent, _window: &mut Window, cx: &mut App| {
            if let Some(target) = target.as_ref() {
                let _ = target.update(cx, |view, cx| {
                    view.handle_emergency_stop_click(run_id.clone(), cx);
                });
            }
        },
    )
    .into_any_element()
}

fn render_queue_header(theme: &Theme, count: usize, column_width: f32) -> AnyElement {
    let label = queue_texts::queue_header_label(count);
    let aria = queue_texts::queue_header_aria_label(count);
    let header = div()
        .id(queue_texts::QUEUE_HEADER_ID)
        .debug_selector(|| queue_texts::QUEUE_HEADER_ID.to_string())
        .accessibility_id(queue_texts::QUEUE_HEADER_ID)
        .role(Role::Heading)
        .aria_label(aria)
        .w(px(column_width))
        .pt(px(TIMELINE_GAP))
        .pb(px(CONTENT_GAP / 2.0))
        .border_t_1()
        .border_color(rgb(theme.palette.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.muted_foreground))
        .child(label);
    div()
        .w_full()
        .flex()
        .justify_center()
        .child(header)
        .into_any_element()
}

struct QueueRowRenderState {
    editing: bool,
    updating: bool,
    send_in_progress: bool,
    removing: bool,
    connected: bool,
    column_width: f32,
    origin: FocusOrigin,
    target: Option<WeakEntity<MainWindow>>,
}

/// Render one queued message row in its own function so agent sender details can plug in later.
fn render_queued_message_row(
    theme: &Theme,
    row: &QueuedMessageRow,
    state: &QueueRowRenderState,
    focus_map: &Rc<RefCell<HashMap<String, FocusHandle>>>,
    cx: &mut App,
) -> AnyElement {
    let run_id = row.run_id.as_str();
    let stacked = state.column_width < QUEUE_STACK_COLUMN_WIDTH;
    let border_color = if state.editing {
        theme.palette.accent
    } else {
        theme.palette.border
    };
    let text_el = queued_text_block(theme, run_id, &row.text, state.editing);
    let controls = queued_row_controls(theme, run_id, state, focus_map, cx);
    let row_selector = format!("{}{}", queue_texts::QUEUE_ROW_PREFIX, run_id);
    let mut card = div()
        .id(row_selector.clone())
        .debug_selector(move || row_selector.clone())
        .role(Role::Group)
        .aria_label(row.text.clone())
        .w(px(state.column_width))
        .px(px(TIMELINE_MESSAGE_PADDING_X))
        .py(px(TIMELINE_MESSAGE_PADDING_Y))
        .bg(rgb(theme.palette.panel))
        .border_1()
        .border_color(rgb(border_color))
        .rounded_sm()
        .gap(px(CONTENT_GAP))
        .flex();
    card = if stacked {
        card.flex_col().items_stretch()
    } else {
        card.flex_row().items_center().justify_between()
    };
    card = card.child(text_el).child(controls);
    div()
        .w_full()
        .flex()
        .justify_center()
        .py(px(TIMELINE_GAP / 2.0))
        .child(card)
        .into_any_element()
}

fn queued_text_block(theme: &Theme, run_id: &str, text: &str, editing: bool) -> Div {
    let text_selector = format!("{}{}", queue_texts::QUEUE_TEXT_PREFIX, run_id);
    let mut block = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(CONTENT_GAP / 2.0));
    if editing {
        let badge_selector = format!("{}{}", queue_texts::QUEUE_EDITING_LABEL_PREFIX, run_id);
        block = block.child(
            div()
                .id(badge_selector.clone())
                .debug_selector(move || badge_selector.clone())
                .role(Role::Status)
                .aria_label(queue_texts::EDITING_BADGE_ARIA_LABEL)
                .text_size(px(TEXT_SIZE_BODY))
                .text_color(rgb(theme.palette.accent))
                .child(queue_texts::EDITING_BADGE_LABEL),
        );
    }
    block.child(
        div()
            .id(text_selector.clone())
            .debug_selector(move || text_selector.clone())
            .w_full()
            .min_w(px(0.0))
            .text_size(px(TEXT_SIZE_BODY))
            .text_color(rgb(theme.palette.foreground))
            .child(text.to_string()),
    )
}

fn queued_row_controls(
    theme: &Theme,
    run_id: &str,
    state: &QueueRowRenderState,
    focus_map: &Rc<RefCell<HashMap<String, FocusHandle>>>,
    cx: &mut App,
) -> Div {
    let mut controls = div()
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(CONTENT_GAP));
    if state.editing {
        let focus =
            ensure_queue_focus(focus_map, &format!("{CANCEL_FOCUS_PREFIX}{run_id}"), || {
                control_focus_handle(cx)
            });
        let target = state.target.clone();
        let enabled = !state.updating;
        let reason = state
            .updating
            .then_some(queue_texts::SAVE_DISABLED_UPDATING);
        let id = format!("{}{}", queue_texts::QUEUE_CANCEL_PREFIX, run_id);
        let button = queue_action_button(
            theme,
            QueueButtonSpec {
                id,
                label: queue_texts::CANCEL_LABEL,
                aria_label: queue_texts::CANCEL_ARIA_LABEL,
                enabled,
                disabled_reason: reason.map(str::to_string),
                focus,
                origin: state.origin,
            },
            move |_by_key, window, cx| {
                if let Some(target) = target.as_ref() {
                    let _ = target.update(cx, |view, cx| view.handle_queue_edit_cancel(window, cx));
                }
            },
        );
        return controls.child(button);
    }
    controls = controls.child(edit_button(theme, run_id, state, focus_map, cx));
    controls.child(remove_button(theme, run_id, state, focus_map, cx))
}

fn edit_button(
    theme: &Theme,
    run_id: &str,
    state: &QueueRowRenderState,
    focus_map: &Rc<RefCell<HashMap<String, FocusHandle>>>,
    cx: &mut App,
) -> Stateful<Div> {
    let focus = ensure_queue_focus(focus_map, &format!("{EDIT_FOCUS_PREFIX}{run_id}"), || {
        control_focus_handle(cx)
    });
    let enabled = !state.removing && !state.updating && !state.send_in_progress;
    let disabled_reason = if state.removing {
        Some(queue_texts::REMOVING_DISABLED_REASON.to_string())
    } else if state.updating {
        Some(queue_texts::SAVE_DISABLED_UPDATING.to_string())
    } else if state.send_in_progress {
        Some(queue_texts::EDIT_DISABLED_SENDING.to_string())
    } else {
        None
    };
    let target = state.target.clone();
    let run_id_owned = run_id.to_string();
    queue_action_button(
        theme,
        QueueButtonSpec {
            id: format!("{}{}", queue_texts::QUEUE_EDIT_PREFIX, run_id),
            label: queue_texts::EDIT_LABEL,
            aria_label: queue_texts::EDIT_ARIA_LABEL,
            enabled,
            disabled_reason,
            focus,
            origin: state.origin,
        },
        move |_by_key, window, cx| {
            if let Some(target) = target.as_ref() {
                let _ = target.update(cx, |view, cx| {
                    view.handle_queue_edit_start(run_id_owned.clone(), window, cx);
                });
            }
        },
    )
}

fn remove_button_spec(
    run_id: &str,
    state: &QueueRowRenderState,
    focus: FocusHandle,
) -> QueueButtonSpec {
    let label = if state.removing {
        queue_texts::REMOVING_LABEL
    } else {
        queue_texts::REMOVE_LABEL
    };
    let disabled_reason = if state.removing {
        Some(queue_texts::REMOVING_DISABLED_REASON.to_string())
    } else if !state.connected {
        Some(queue_texts::REMOVE_DISABLED_CONNECTION.to_string())
    } else {
        None
    };
    QueueButtonSpec {
        id: format!("{}{}", queue_texts::QUEUE_REMOVE_PREFIX, run_id),
        label,
        aria_label: queue_texts::REMOVE_ARIA_LABEL,
        enabled: state.connected && !state.removing,
        disabled_reason,
        focus,
        origin: state.origin,
    }
}

fn remove_button(
    theme: &Theme,
    run_id: &str,
    state: &QueueRowRenderState,
    focus_map: &Rc<RefCell<HashMap<String, FocusHandle>>>,
    cx: &mut App,
) -> Stateful<Div> {
    let focus = ensure_queue_focus(focus_map, &format!("{REMOVE_FOCUS_PREFIX}{run_id}"), || {
        control_focus_handle(cx)
    });
    let target = state.target.clone();
    let run_id_owned = run_id.to_string();
    let return_focus = focus.clone();
    let spec = remove_button_spec(run_id, state, focus);
    queue_action_button(theme, spec, move |by_key, window, cx| {
        let return_handle = if by_key {
            crate::control_look::record_pending_check_return(return_focus.clone(), window, cx);
            Some(return_focus.clone())
        } else {
            None
        };
        if let Some(target) = target.as_ref() {
            let _ = target.update(cx, |view, cx| {
                view.handle_queue_remove(run_id_owned.clone(), by_key, return_handle, cx);
            });
        }
    })
}

struct QueueButtonSpec {
    id: String,
    label: &'static str,
    aria_label: &'static str,
    enabled: bool,
    disabled_reason: Option<String>,
    focus: FocusHandle,
    origin: FocusOrigin,
}

fn queue_action_button(
    theme: &Theme,
    spec: QueueButtonSpec,
    activate: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let selector = spec.id.clone();
    let mut button = div()
        .id(spec.id)
        .debug_selector(move || selector.clone())
        .role(Role::Button)
        .aria_label(spec.aria_label)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(spec.label);
    if spec.enabled {
        button = button.on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                if event.click_count() <= 1 {
                    activate(event.is_keyboard(), window, cx);
                }
            },
        );
    }
    let look = ControlLook::button(theme.palette, spec.origin, spec.enabled)
        .with_disabled_reason(spec.disabled_reason);
    apply_control_look(button, Some(&spec.focus), look)
}

/// Render the main composer control while editing a queued message.
pub(crate) fn render_queue_save_button(
    theme: &Theme,
    button_state: &QueueEditButtonState,
    width: f32,
    focus: &FocusHandle,
    origin: FocusOrigin,
    click: ClickAction,
) -> Stateful<Div> {
    let mut button = div()
        .id("composer-send")
        .debug_selector(|| "composer-send".to_string())
        .accessibility_id("composer-send")
        .role(Role::Button)
        .aria_label(button_state.aria_label)
        .w(px(width))
        .h(px(COMPOSER_ROW_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .child(button_state.label);
    if button_state.enabled {
        button = button.on_click(
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                if event.click_count() <= 1 {
                    click(event, window, cx);
                }
            },
        );
    }
    let look = ControlLook::button(theme.palette, origin, button_state.enabled)
        .with_disabled_reason(button_state.disabled_reason.clone());
    apply_control_look(button, Some(focus), look)
}

/// Props for rendering the standing refused-edit notice under the top bar. Spec 13 E19.
pub struct QueueEditNoticeProps<'a> {
    pub theme: &'a Theme,
    pub notice: &'a QueueEditNotice,
    pub close_focus: &'a FocusHandle,
    pub copy_focus: &'a FocusHandle,
    pub text_focus: &'a FocusHandle,
    pub origin: FocusOrigin,
    pub copied: bool,
    pub selection: Option<Range<usize>>,
}

/// Render the standing notice under the top bar for a refused queue update. Spec 13 E19.
pub fn render_queue_edit_notice(
    props: QueueEditNoticeProps<'_>,
    text_actions: SelectableNoticeTextActions,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let text_el = render_queue_notice_text(&props, text_actions);
    let mut actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .flex_none()
        .max_w_full()
        .gap(px(CONTENT_GAP));
    if props.notice.reason.is_some() {
        actions = actions.child(render_queue_notice_copy(&props, on_copy));
    }
    actions = actions.child(notice_close_button(
        props.theme,
        props.close_focus,
        props.origin,
        on_close,
    ));
    let row = notice_row_shell(props.theme, props.notice.text.clone())
        .child(text_el)
        .child(actions);
    div().w_full().flex_none().child(row)
}

fn notice_row_shell(theme: &Theme, aria_label: String) -> Stateful<Div> {
    div()
        .id(queue_texts::EDIT_NOTICE_ID)
        .debug_selector(|| queue_texts::EDIT_NOTICE_ID.to_string())
        .role(Role::Alert)
        .aria_label(aria_label)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .w_full()
        .flex_none()
        .gap(px(CONTENT_GAP))
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .bg(rgb(theme.palette.panel))
        .border_b_1()
        .border_color(rgb(theme.palette.border))
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
}

fn render_queue_notice_text(
    props: &QueueEditNoticeProps<'_>,
    text_actions: SelectableNoticeTextActions,
) -> Stateful<Div> {
    render_selectable_notice_text(
        SelectableNoticeTextProps {
            id: queue_texts::EDIT_NOTICE_TEXT_ID.to_string(),
            debug_id: queue_texts::EDIT_NOTICE_TEXT_ID.to_string(),
            text: props.notice.display.clone(),
            selection: props.selection.clone(),
            palette: props.theme.palette,
            focus: props.text_focus,
            single_line: false,
        },
        text_actions,
    )
    .min_w(px(NOTICE_TEXT_MIN_WIDTH))
}

fn render_queue_notice_copy(
    props: &QueueEditNoticeProps<'_>,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let copy_props = NoticeCopyControlProps {
        id: queue_texts::EDIT_NOTICE_COPY_ID.to_string(),
        debug_id: queue_texts::EDIT_NOTICE_COPY_ID.to_string(),
        aria_label: queue_texts::EDIT_NOTICE_COPY_ARIA_LABEL,
        copied: props.copied,
        focus: props.copy_focus,
        palette: props.theme.palette,
        origin: props.origin,
        bordered: true,
    };
    render_notice_copy_control(copy_props, on_copy)
}

fn notice_close_button(
    theme: &Theme,
    focus: &FocusHandle,
    origin: FocusOrigin,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let button = div()
        .id(queue_texts::EDIT_NOTICE_CLOSE_ID)
        .debug_selector(|| queue_texts::EDIT_NOTICE_CLOSE_ID.to_string())
        .role(Role::Button)
        .aria_label(queue_texts::EDIT_NOTICE_CLOSE_ARIA_LABEL)
        .flex_none()
        .whitespace_nowrap()
        .flex()
        .items_center()
        .justify_center()
        .px(px(CONTROL_PADDING_X))
        .py(px(CONTROL_PADDING_Y))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded_sm()
        .text_size(px(TEXT_SIZE_BODY))
        .text_color(rgb(theme.palette.foreground))
        .on_click(action)
        .child(queue_texts::EDIT_NOTICE_CLOSE_LABEL);
    apply_control_look(
        button,
        Some(focus),
        ControlLook::button(theme.palette, origin, true),
    )
}

fn ensure_queue_focus(
    map: &Rc<RefCell<HashMap<String, FocusHandle>>>,
    key: &str,
    make: impl FnOnce() -> FocusHandle,
) -> FocusHandle {
    if let Some(handle) = map.borrow().get(key) {
        return handle.clone();
    }
    let handle = make();
    map.borrow_mut().insert(key.to_string(), handle.clone());
    handle
}

fn prune_queue_focus(
    map: &Rc<RefCell<HashMap<String, FocusHandle>>>,
    keep_runs: &BTreeSet<String>,
) {
    map.borrow_mut().retain(|key, _| match key.split_once(':') {
        Some((_, run_id)) => keep_runs.contains(run_id),
        None => true,
    });
}
