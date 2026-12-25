//! GPUI host for the sidebar thread row context menu of spec 09 B19, B24, B48, B73 and B74.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, Entity, KeyDownEvent, MouseButton, Pixels, Point,
    Subscription, Window, div, px,
};

use crate::catalog_data::CatalogData;
use crate::main_window::MainWindow;
use crate::menu::{MenuEntry, MenuEvent, MenuView};
use crate::open_parts_state::OpenPartsState;
use crate::row_menu_model::{
    MenuRect, ROW_MENU_EDGE_MARGIN, RowMenuState, clamp_menu_position, estimated_menu_height,
    is_row_menu_key, is_row_rename_key, row_menu_entries,
};
use crate::shortcuts::Platform;
use crate::theme::PANEL_WIDTH;
use crate::thread_list_view::thread_row_id;
use crate::thread_rename_model::RenameTarget;

const ROW_MENU_LAYER_ID: &str = "thread-row-menu-layer";
const ROW_MENU_ANCHOR_INSET_X: f32 = 16.0;
const ROW_MENU_FALLBACK_X: f32 = 24.0;
const ROW_MENU_FALLBACK_Y: f32 = 96.0;

pub(crate) struct RowMenuHost {
    state: RowMenuState,
    menu: Entity<MenuView>,
    row_bounds: Rc<RefCell<BTreeMap<String, Bounds<Pixels>>>>,
    pending_close: bool,
    pending_missing_row_index: Option<usize>,
    _subscription: Option<Subscription>,
}

impl RowMenuHost {
    pub(crate) fn new(cx: &mut Context<MainWindow>, open_parts: Entity<OpenPartsState>) -> Self {
        let menu = cx.new(|cx| MenuView::new(cx, open_parts));
        Self {
            state: RowMenuState::new(),
            menu,
            row_bounds: Rc::new(RefCell::new(BTreeMap::new())),
            pending_close: false,
            pending_missing_row_index: None,
            _subscription: None,
        }
    }

    pub(crate) fn menu(&self) -> Entity<MenuView> {
        self.menu.clone()
    }

    pub(crate) fn is_open(&self) -> bool {
        self.state.is_open()
    }

    pub(crate) fn open_thread_id(&self) -> Option<&str> {
        self.state.open_menu().map(|open| open.thread_id.as_str())
    }

    pub(crate) fn row_bounds_store(&self) -> Rc<RefCell<BTreeMap<String, Bounds<Pixels>>>> {
        Rc::clone(&self.row_bounds)
    }

    pub(crate) fn prune_bounds(&mut self, catalog: &CatalogData) {
        self.row_bounds
            .borrow_mut()
            .retain(|thread_id, _| catalog.thread(thread_id).is_some_and(|row| !row.retired));
    }
}

impl MainWindow {
    pub fn is_row_menu_open(&self) -> bool {
        self.row_menu.is_open()
    }

    pub fn row_menu_view(&self) -> Entity<MenuView> {
        self.row_menu.menu()
    }

    pub(crate) fn install_row_menu(&mut self, cx: &mut Context<Self>) {
        let menu = self.row_menu.menu();
        let subscription = cx.subscribe(&menu, |this, _menu, event: &MenuEvent, cx| {
            this.on_row_menu_event_queued(event.clone(), cx);
        });
        self.row_menu._subscription = Some(subscription);
    }

    pub(crate) fn handle_thread_row_key_down(
        &mut self,
        thread_id: &str,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if crate::held_key::key_event_is_held(event, window, cx) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if is_row_rename_key(
            key,
            modifiers.shift,
            modifiers.control,
            modifiers.alt,
            modifiers.platform,
            modifiers.function,
        ) {
            cx.stop_propagation();
            self.start_thread_rename(thread_id, RenameTarget::SidebarRow, window, cx);
            return;
        }
        if is_row_menu_key(
            key,
            modifiers.shift,
            modifiers.control,
            modifiers.alt,
            modifiers.platform,
            modifiers.function,
            Platform::current(),
        ) {
            cx.stop_propagation();
            self.open_row_menu_at_row(thread_id.to_string(), window, cx);
        }
    }

    /// Open the row menu at the pointer without opening or selecting the thread (09 B73).
    pub(crate) fn open_row_menu_at_pointer(
        &mut self,
        thread_id: String,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.catalog_has_active_thread(&thread_id) {
            return;
        }
        let row_key = thread_row_id(&thread_id);
        self.thread_list.row_focus_from_pointer = Some(row_key.clone());
        let handle = self.sidebar_row_focus(row_key, window, cx);
        window.focus(&handle, cx);
        self.open_row_menu_at(
            thread_id,
            position.x.as_f32(),
            position.y.as_f32(),
            false,
            window,
            cx,
        );
    }

    /// Open the row menu anchored to the focused row for keyboard triggers (09 B73).
    pub(crate) fn open_row_menu_at_row(
        &mut self,
        thread_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.catalog_has_active_thread(&thread_id) {
            return;
        }
        let (anchor_x, anchor_y) = match self.row_menu.row_bounds.borrow().get(&thread_id) {
            Some(bounds) => (
                bounds.origin.x.as_f32() + ROW_MENU_ANCHOR_INSET_X,
                bounds.origin.y.as_f32() + bounds.size.height.as_f32(),
            ),
            None => (ROW_MENU_FALLBACK_X, ROW_MENU_FALLBACK_Y),
        };
        self.open_row_menu_at(thread_id, anchor_x, anchor_y, true, window, cx);
    }

    fn catalog_has_active_thread(&self, thread_id: &str) -> bool {
        self.view
            .catalog()
            .thread(thread_id)
            .is_some_and(|row| !row.retired)
    }

    fn open_row_menu_at(
        &mut self,
        thread_id: String,
        anchor_x: f32,
        anchor_y: f32,
        opened_by_keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_operate = self.can_operate_threads();
        let viewport = window.viewport_size();
        let rect: MenuRect = clamp_menu_position(
            anchor_x,
            anchor_y,
            PANEL_WIDTH,
            estimated_menu_height(can_operate),
            viewport.width.as_f32(),
            viewport.height.as_f32(),
            ROW_MENU_EDGE_MARGIN,
        );
        let entries = build_menu_entries(can_operate);
        let state = std::mem::take(&mut self.row_menu.state);
        self.row_menu.state = state.open(thread_id, rect, opened_by_keyboard);
        self.row_menu.pending_close = false;
        self.row_menu.pending_missing_row_index = None;
        let menu = self.row_menu.menu();
        menu.update(cx, |menu, cx| menu.open(entries, window, cx));
        cx.notify();
    }

    fn on_row_menu_event_queued(&mut self, event: MenuEvent, cx: &mut Context<Self>) {
        match event {
            MenuEvent::Dismissed => {
                if let Some(open) = self.row_menu.state.open_menu()
                    && !open.opened_by_keyboard
                {
                    self.thread_list.row_focus_from_pointer = Some(thread_row_id(&open.thread_id));
                }
                let state = std::mem::take(&mut self.row_menu.state);
                self.row_menu.state = state.close();
                self.row_menu.pending_close = false;
                cx.notify();
            }
            MenuEvent::Selected(index) => {
                let can_operate = self.can_operate_threads();
                let by_keyboard = self.row_menu.menu.read(cx).last_select_by_keyboard();
                let state = std::mem::take(&mut self.row_menu.state);
                let (next, chosen) = state.take_selection(index, can_operate);
                self.row_menu.state = next;
                self.row_menu.pending_close = false;
                if let Some((thread_id, action)) = chosen {
                    self.queue_row_menu_action(thread_id, action, by_keyboard, cx);
                }
                cx.notify();
            }
        }
    }

    pub(crate) fn close_row_menu_for_scope(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = std::mem::take(&mut self.row_menu.state);
        self.row_menu.state = state.close();
        self.row_menu.pending_close = false;
        self.row_menu.pending_missing_row_index = None;
        let menu = self.row_menu.menu();
        if menu.read(cx).is_open() {
            menu.update(cx, |menu, cx| menu.close(window, cx));
        }
    }

    pub(crate) fn close_row_menu_for_environment(&mut self, cx: &mut Context<Self>) {
        let state = std::mem::take(&mut self.row_menu.state);
        let (next, closed) = state.on_environment_changed();
        self.row_menu.state = next;
        self.row_menu.pending_missing_row_index = None;
        if closed {
            self.row_menu.pending_close = true;
            cx.notify();
        }
    }

    pub(crate) fn sync_row_menu_for_catalog(&mut self, cx: &mut Context<Self>) {
        let open_row_index = self.row_menu.state.open_menu().and_then(|open| {
            let key = thread_row_id(&open.thread_id);
            self.ordered_sidebar_row_keys()
                .iter()
                .position(|candidate| candidate == &key)
        });
        self.row_menu.prune_bounds(self.view.catalog());
        let state = std::mem::take(&mut self.row_menu.state);
        let (next, closed) = state.on_catalog_changed(self.view.catalog());
        self.row_menu.state = next;
        if closed {
            self.row_menu.pending_close = true;
            self.row_menu.pending_missing_row_index = Some(open_row_index.unwrap_or(0));
            cx.notify();
        }
    }

    pub(crate) fn flush_pending_row_menu_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.row_menu.pending_close {
            return;
        }
        self.row_menu.pending_close = false;
        let missing_index = self.row_menu.pending_missing_row_index.take();
        let menu = self.row_menu.menu();
        if let Some(index) = missing_index {
            if menu.read(cx).is_open() {
                menu.update(cx, |menu, cx| menu.close_without_restore(window, cx));
            }
            self.update_thread_list(cx);
            self.focus_nearest_visible_sidebar_row(index, window, cx);
            return;
        }
        if menu.read(cx).is_open() {
            menu.update(cx, |menu, cx| menu.close(window, cx));
        }
    }

    pub(crate) fn render_row_menu_layer(&self, cx: &App) -> Option<AnyElement> {
        let open = self.row_menu.state.open_menu()?;
        if !self.row_menu.menu.read(cx).is_open() {
            return None;
        }
        Some(
            div()
                .id(ROW_MENU_LAYER_ID)
                .debug_selector(|| ROW_MENU_LAYER_ID.to_string())
                .occlude()
                .absolute()
                .left(px(open.left))
                .top(px(open.top))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .child(self.row_menu.menu.clone())
                .into_any_element(),
        )
    }
}

fn build_menu_entries(can_operate: bool) -> Vec<MenuEntry> {
    row_menu_entries(can_operate)
        .into_iter()
        .map(|spec| {
            let mut entry = MenuEntry::new(spec.label);
            if spec.destructive {
                entry = entry.destructive();
            }
            if !spec.enabled {
                entry = entry.disabled();
            }
            if let Some(reason) = spec.disabled_reason {
                entry = entry.with_disabled_reason(reason);
            }
            entry
        })
        .collect()
}
