//! Sidebar Tab stepping, overlay Tab cycling and sidebar focus recovery helpers.

use std::ops::Range;

use gpui::{Context, FocusHandle, ScrollStrategy, Window};

use crate::control_look::record_keyboard_focus_step;
use crate::control_look_rule::{FocusArea, nearest_visible_row_index};
use crate::main_window::MainWindow;
use crate::sidebar_frame::SidebarMode;
use crate::theme::SIDEBAR_ROW_HEIGHT;
use crate::thread_list_view::thread_row_id;

pub(crate) struct SidebarRowEntry {
    pub(crate) row_key: String,
    pub(crate) list_index: usize,
}

impl MainWindow {
    pub(crate) fn cycle_sidebar_overlay_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let new_enabled = self.new_thread_enabled(cx);
        let new_focus = self.new_thread_button_focus().clone();
        let settings_focus = self.settings_ui.sidebar_focus.clone();
        let undo_focus = self.discard_undo_focus_if_rendered(window);
        let row_count = self.sidebar_interactive_count();
        let focused = window.focused(cx);
        if let Some(ref handle) = focused {
            let row_pos = self
                .sidebar_row_position(handle)
                .map(|(index, _)| (index, false))
                .or_else(|| {
                    self.sidebar_discard_row_position(handle)
                        .map(|(index, _)| (index, true))
                });
            if let Some((index, from_discard)) = row_pos {
                return self.step_inside_sidebar_overlay_rows(
                    index,
                    from_discard,
                    backwards,
                    new_enabled,
                    &new_focus,
                    &settings_focus,
                    undo_focus.as_ref(),
                    row_count,
                    window,
                    cx,
                );
            }
        }
        self.step_from_sidebar_overlay_edge(
            focused.as_ref(),
            backwards,
            new_enabled,
            &new_focus,
            &settings_focus,
            undo_focus.as_ref(),
            row_count,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn step_inside_sidebar_overlay_rows(
        &mut self,
        index: usize,
        from_discard: bool,
        backwards: bool,
        new_enabled: bool,
        new_focus: &FocusHandle,
        settings_focus: &FocusHandle,
        undo_focus: Option<&FocusHandle>,
        row_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !from_discard
            && !backwards
            && let Some(entry) = self.sidebar_entry_at(index)
            && self.sidebar_row_can_discard(&entry.row_key)
        {
            return self.focus_sidebar_discard_and_mark(&entry, window, cx);
        }
        if from_discard
            && backwards
            && let Some(entry) = self.sidebar_entry_at(index)
        {
            return self.focus_sidebar_row_and_mark(&entry, window, cx);
        }
        let next_index = if backwards {
            index.checked_sub(1)
        } else if index + 1 < row_count {
            Some(index + 1)
        } else {
            None
        };
        if let Some(entry) = next_index.and_then(|next| self.sidebar_entry_at(next)) {
            return self.focus_sidebar_row_and_mark(&entry, window, cx);
        }
        let edge = if backwards {
            if new_enabled {
                new_focus
            } else {
                undo_focus.unwrap_or(settings_focus)
            }
        } else {
            settings_focus
        };
        focus_and_mark_key(edge, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn step_from_sidebar_overlay_edge(
        &mut self,
        focused: Option<&FocusHandle>,
        backwards: bool,
        new_enabled: bool,
        new_focus: &FocusHandle,
        settings_focus: &FocusHandle,
        undo_focus: Option<&FocusHandle>,
        row_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let first = (row_count > 0).then(|| self.sidebar_entry_at(0)).flatten();
        let last = row_count
            .checked_sub(1)
            .and_then(|idx| self.sidebar_entry_at(idx));
        let tail = undo_focus.unwrap_or(settings_focus);
        if focused == Some(new_focus) {
            if backwards {
                return focus_and_mark_key(tail, window, cx);
            }
            return self.focus_entry_or_handle(first.as_ref(), settings_focus, window, cx);
        }
        if focused == Some(settings_focus) {
            if backwards {
                let fallback = if new_enabled { new_focus } else { tail };
                return self.focus_entry_or_handle(last.as_ref(), fallback, window, cx);
            }
            if let Some(undo) = undo_focus {
                return focus_and_mark_key(undo, window, cx);
            }
        } else if undo_focus.is_some() && focused == undo_focus && backwards {
            return focus_and_mark_key(settings_focus, window, cx);
        } else if backwards {
            return focus_and_mark_key(tail, window, cx);
        }
        if new_enabled {
            return focus_and_mark_key(new_focus, window, cx);
        }
        self.focus_entry_or_handle(first.as_ref(), settings_focus, window, cx)
    }

    fn focus_entry_or_handle(
        &mut self,
        entry: Option<&SidebarRowEntry>,
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match entry {
            Some(entry) => self.focus_sidebar_row_and_mark(entry, window, cx),
            None => focus_and_mark_key(fallback, window, cx),
        }
    }

    pub(crate) fn focus_nearest_visible_sidebar_row(
        &mut self,
        fallback_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let previous_list_index = match self.last_focus_area {
            FocusArea::SidebarRow { list_index, .. } => list_index,
            _ => self
                .sidebar_list_index_at(fallback_index)
                .unwrap_or(fallback_index),
        };
        let visible = self.sidebar_visible_range();
        let list_indices = self.sidebar_visible_interactive_list_indices(&visible);
        let chosen_list_index = nearest_visible_row_index(
            previous_list_index,
            visible.start,
            visible.end,
            &list_indices,
        )
        .and_then(|pos| list_indices.get(pos).copied());
        if let Some(entry) = chosen_list_index.and_then(|li| self.sidebar_entry_for_list_index(li))
        {
            let handle = self.sidebar_row_focus(entry.row_key, window, cx);
            window.focus(&handle, cx);
            cx.notify();
            return true;
        }
        self.focus_sidebar_fallback(window, cx)
    }

    pub(crate) fn sidebar_thread_row_visible(&self, thread_id: &str) -> bool {
        let Some((_, list_index)) = self.sidebar_row_key_position(&thread_row_id(thread_id)) else {
            return false;
        };
        self.sidebar_visible_range().contains(&list_index)
    }

    fn sidebar_visible_range(&self) -> Range<usize> {
        let total = self.sidebar_list_len();
        if total == 0 {
            return 0..0;
        }
        let state = self.thread_list.scroll_handle.0.borrow();
        let base = &state.base_handle;
        let bounds_height = base.bounds().size.height.as_f32();
        if bounds_height <= 0.0 || SIDEBAR_ROW_HEIGHT <= 0.0 {
            return 0..total;
        }
        let scroll_top = (-base.offset().y.as_f32()).max(0.0);
        let start = (scroll_top / SIDEBAR_ROW_HEIGHT).floor() as usize;
        let end = ((scroll_top + bounds_height) / SIDEBAR_ROW_HEIGHT).ceil() as usize;
        start.min(total)..end.min(total)
    }

    fn focus_sidebar_row_entry(
        &mut self,
        entry: Option<&SidebarRowEntry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entry) = entry else {
            return false;
        };
        let handle = self.sidebar_row_focus(entry.row_key.clone(), window, cx);
        self.thread_list
            .scroll_handle
            .scroll_to_item(entry.list_index, ScrollStrategy::Nearest);
        window.focus(&handle, cx);
        cx.notify();
        true
    }

    pub(crate) fn focus_sidebar_row_and_mark(
        &mut self,
        entry: &SidebarRowEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let moved = self.focus_sidebar_row_entry(Some(entry), window, cx);
        if moved {
            record_keyboard_focus_step(window, cx);
        }
        moved
    }

    fn focus_sidebar_discard_and_mark(
        &mut self,
        entry: &SidebarRowEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let handle = self.discard_control_focus(entry.row_key.clone(), window, cx);
        self.thread_list
            .scroll_handle
            .scroll_to_item(entry.list_index, ScrollStrategy::Nearest);
        window.focus(&handle, cx);
        record_keyboard_focus_step(window, cx);
        cx.notify();
        true
    }

    pub(crate) fn focus_sidebar_fallback(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        for handle in [
            self.new_thread_button_focus(),
            &self.settings_ui.sidebar_focus,
            &self.sidebar_toggle_focus,
        ] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    pub(crate) fn focus_sidebar_footer_fallback(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        for handle in [
            &self.settings_ui.sidebar_focus,
            self.new_thread_button_focus(),
            &self.sidebar_toggle_focus,
        ] {
            if handle.is_rendered(window) {
                window.focus(handle, cx);
                return true;
            }
        }
        false
    }

    pub(crate) fn step_sidebar_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.frame.view().sidebar == SidebarMode::Nothing {
            return false;
        }
        let Some(focused) = window.focused(cx) else {
            return false;
        };
        let row_count = self.sidebar_interactive_count();
        if row_count == 0 {
            return false;
        }
        if let Some(handled) = self.step_sidebar_row_tab(&focused, row_count, backwards, window, cx)
        {
            return handled;
        }
        let target_index = if !backwards && focused == *self.new_thread_button_focus() {
            Some(0)
        } else if backwards && focused == self.settings_ui.sidebar_focus {
            row_count.checked_sub(1)
        } else {
            None
        };
        target_index
            .and_then(|idx| self.sidebar_entry_at(idx))
            .is_some_and(|entry| self.focus_sidebar_row_and_mark(&entry, window, cx))
    }

    fn step_sidebar_row_tab(
        &mut self,
        focused: &FocusHandle,
        row_count: usize,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if let Some((index, _)) = self.sidebar_row_position(focused) {
            if !backwards
                && let Some(entry) = self.sidebar_entry_at(index)
                && self.sidebar_row_can_discard(&entry.row_key)
            {
                return Some(self.focus_sidebar_discard_and_mark(&entry, window, cx));
            }
            let next = if backwards {
                index.checked_sub(1)
            } else if index + 1 < row_count {
                Some(index + 1)
            } else {
                None
            };
            return Some(
                next.and_then(|idx| self.sidebar_entry_at(idx))
                    .is_some_and(|entry| self.focus_sidebar_row_and_mark(&entry, window, cx)),
            );
        }
        let (index, _) = self.sidebar_discard_row_position(focused)?;
        let next = if backwards {
            Some(index)
        } else if index + 1 < row_count {
            Some(index + 1)
        } else {
            None
        };
        Some(
            next.and_then(|idx| self.sidebar_entry_at(idx))
                .is_some_and(|entry| self.focus_sidebar_row_and_mark(&entry, window, cx)),
        )
    }

    pub(crate) fn redirect_sidebar_entry_tab(
        &mut self,
        backwards: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(focused) = window.focused(cx) else {
            return false;
        };
        if self.sidebar_row_position(&focused).is_none() {
            return false;
        }
        let row_count = self.sidebar_interactive_count();
        let target_index = if backwards {
            row_count.checked_sub(1)
        } else if row_count > 0 {
            Some(0)
        } else {
            None
        };
        target_index
            .and_then(|idx| self.sidebar_entry_at(idx))
            .is_some_and(|entry| self.focus_sidebar_row_and_mark(&entry, window, cx))
    }

    pub(crate) fn scroll_focused_sidebar_row_into_view(&self, window: &Window, cx: &Context<Self>) {
        let Some(focused) = window.focused(cx) else {
            return;
        };
        if let Some((_, list_index)) = self
            .sidebar_row_position(&focused)
            .or_else(|| self.sidebar_discard_row_position(&focused))
        {
            self.thread_list
                .scroll_handle
                .scroll_to_item(list_index, ScrollStrategy::Nearest);
        }
    }

    fn sidebar_draft_count(&self) -> usize {
        self.thread_list.drafts.row_keys().count()
    }

    pub(crate) fn sidebar_interactive_count(&self) -> usize {
        self.sidebar_draft_count() + self.thread_list.rows.len()
    }

    fn sidebar_list_index_at(&self, index: usize) -> Option<usize> {
        let draft_count = self.sidebar_draft_count();
        if index < draft_count {
            return Some(index);
        }
        let thread_index = index - draft_count;
        if thread_index >= self.thread_list.rows.len() {
            return None;
        }
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        Some(draft_count + separator + thread_index)
    }

    fn sidebar_entry_at(&self, index: usize) -> Option<SidebarRowEntry> {
        let mut draft_count = 0usize;
        for (draft_index, row_key) in self.thread_list.drafts.row_keys().enumerate() {
            if draft_index == index {
                return Some(SidebarRowEntry {
                    row_key,
                    list_index: draft_index,
                });
            }
            draft_count += 1;
        }
        let thread_index = index.checked_sub(draft_count)?;
        let row = self.thread_list.rows.get(thread_index)?;
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        Some(SidebarRowEntry {
            row_key: thread_row_id(&row.thread_id),
            list_index: draft_count + separator + thread_index,
        })
    }

    fn sidebar_entry_for_list_index(&self, list_index: usize) -> Option<SidebarRowEntry> {
        let mut draft_count = 0usize;
        for (draft_index, row_key) in self.thread_list.drafts.row_keys().enumerate() {
            if draft_index == list_index {
                return Some(SidebarRowEntry {
                    row_key,
                    list_index,
                });
            }
            draft_count += 1;
        }
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        let thread_offset = draft_count + separator;
        let thread_index = list_index.checked_sub(thread_offset)?;
        let row = self.thread_list.rows.get(thread_index)?;
        Some(SidebarRowEntry {
            row_key: thread_row_id(&row.thread_id),
            list_index,
        })
    }

    fn sidebar_visible_interactive_list_indices(&self, visible: &Range<usize>) -> Vec<usize> {
        let draft_count = self.sidebar_draft_count();
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        let thread_offset = draft_count + separator;
        let thread_end = thread_offset + self.thread_list.rows.len();
        visible
            .clone()
            .filter(|&li| li < draft_count || (li >= thread_offset && li < thread_end))
            .collect()
    }

    pub(crate) fn sidebar_row_position(&self, handle: &FocusHandle) -> Option<(usize, usize)> {
        let (row_key, _) = self
            .thread_list
            .focus_handles
            .iter()
            .find(|(_, candidate)| *candidate == handle)?;
        self.sidebar_row_key_position(row_key)
    }

    pub(crate) fn sidebar_discard_row_position(
        &self,
        handle: &FocusHandle,
    ) -> Option<(usize, usize)> {
        let row_key = self.discard_row_key_for_handle(handle)?;
        self.sidebar_row_key_position(&row_key)
    }

    fn sidebar_row_key_position(&self, row_key: &str) -> Option<(usize, usize)> {
        let mut draft_count = 0usize;
        for (index, key) in self.thread_list.drafts.row_keys().enumerate() {
            draft_count += 1;
            if key == row_key {
                return Some((index, index));
            }
        }
        let thread_id = row_key.strip_prefix("thread-row:")?;
        let separator = usize::from(draft_count > 0 && !self.thread_list.rows.is_empty());
        let thread_index = self
            .thread_list
            .rows
            .iter()
            .position(|row| row.thread_id == thread_id)?;
        Some((
            draft_count + thread_index,
            draft_count + separator + thread_index,
        ))
    }
}

fn focus_and_mark_key(
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<MainWindow>,
) -> bool {
    window.focus(handle, cx);
    record_keyboard_focus_step(window, cx);
    true
}
