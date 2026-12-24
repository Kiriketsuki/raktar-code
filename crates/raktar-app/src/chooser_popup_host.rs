//! Main window wiring of the open chooser list, its placement and refresh. Spec 10 B11.

use gpui::{App, Context, Window};

use crate::chooser_model::ChooserViewModel;
use crate::chooser_texts;
use crate::chooser_view::{PopupAnchor, PopupContent, PopupData, PopupPlacement};
use crate::main_window::MainWindow;
use crate::route_view::Route;
use crate::theme::{
    CHOOSER_LIST_MAX_HEIGHT, CHOOSER_LIST_MIN_HEIGHT, COMPOSER_ROW_HEIGHT, CONTENT_GAP,
    TOP_BAR_HEIGHT,
};

impl MainWindow {
    pub(crate) fn chooser_popup_open(&self, cx: &gpui::App) -> bool {
        self.composer
            .popup
            .as_ref()
            .is_some_and(|popup| popup.read_with(cx, |popup, _| popup.is_open()))
    }

    pub(crate) fn focus_after_popup_route_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.route_has_composer()
            && let Some(handle) = self.composer_focus_handle(cx)
        {
            window.focus(&handle, cx);
            return;
        }
        window.focus(&self.root_focus, cx);
    }

    fn chooser_route_key(&self) -> Option<String> {
        match self.view.route() {
            Route::Draft { draft_id } => Some(format!("draft:{draft_id}")),
            Route::Thread { thread_id, .. } => Some(format!("thread:{thread_id}")),
            Route::Home | Route::Unknown => None,
        }
    }

    fn popup_data_with(
        view: ChooserViewModel,
        changing: bool,
        placement: PopupPlacement,
    ) -> PopupData {
        let mode_label = view
            .mode_label
            .unwrap_or(chooser_texts::PERMISSION_MODE_LABEL)
            .to_string();
        PopupData {
            models: view.model_rows,
            modes: view.mode_rows,
            provider_line: Some(view.provider_line),
            mode_label,
            mode_changing: changing,
            mode_known: view.mode_known,
            placement,
        }
    }

    fn popup_placement(&self, window: &Window, cx: &App) -> PopupPlacement {
        let window_height = window.viewport_size().height.as_f32();
        let field_height = self
            .drafts
            .composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.height(cx)))
            .unwrap_or(0.0);
        let field_top = match self.view.route() {
            Route::Draft { .. } => {
                let notices = self.top_notice_height();
                let area_height = (window_height - TOP_BAR_HEIGHT - notices).max(0.0);
                let block_height = field_height + CONTENT_GAP + COMPOSER_ROW_HEIGHT;
                TOP_BAR_HEIGHT
                    + notices
                    + crate::draft_model::draft_composer_top(
                        area_height,
                        window_height,
                        block_height,
                    )
            }
            Route::Thread { .. } => {
                window_height - CONTENT_GAP - COMPOSER_ROW_HEIGHT - CONTENT_GAP - field_height
            }
            Route::Home | Route::Unknown => TOP_BAR_HEIGHT,
        };
        let room = (field_top - TOP_BAR_HEIGHT - CONTENT_GAP).max(0.0);
        PopupPlacement {
            field_height,
            above_field: room >= CHOOSER_LIST_MIN_HEIGHT,
            max_height: room.clamp(CHOOSER_LIST_MIN_HEIGHT, CHOOSER_LIST_MAX_HEIGHT),
        }
    }

    pub(crate) fn open_composer_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.chooser_view_model(cx) else {
            return;
        };
        if view.controls_locked {
            return;
        }
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        let Some(focus) = self.composer_focus_handle(cx) else {
            return;
        };
        let changing = self.composer_mode_changing();
        let placement = self.popup_placement(window, cx);
        let content = PopupContent {
            data: Self::popup_data_with(view, changing, placement),
            return_focus: focus,
        };
        popup.update(cx, |popup, cx| popup.open_models(content, window, cx));
        self.composer.chooser_route = self.chooser_route_key();
        self.composer.chooser_anchor = PopupAnchor::Chooser;
    }

    pub(crate) fn open_mode_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.chooser_view_model(cx) else {
            return;
        };
        if view.controls_locked {
            return;
        }
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        let Some(focus) = self.composer_focus_handle(cx) else {
            return;
        };
        let changing = self.composer_mode_changing();
        let placement = self.popup_placement(window, cx);
        let content = PopupContent {
            data: Self::popup_data_with(view, changing, placement),
            return_focus: focus,
        };
        popup.update(cx, |popup, cx| popup.open_modes(content, window, cx));
        self.composer.chooser_route = self.chooser_route_key();
        self.composer.chooser_anchor = PopupAnchor::Mode;
    }

    pub(crate) fn sync_chooser_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        if !popup.read_with(cx, |popup, _| popup.is_open()) {
            self.composer.chooser_route = None;
            return;
        }
        let route = self.chooser_route_key();
        if route.is_none() || route != self.composer.chooser_route {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            return;
        }
        let Some(view) = self.chooser_view_model(cx) else {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            return;
        };
        if view.controls_locked {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            if matches!(self.view.route(), Route::Thread { .. }) {
                self.composer.focus_pending = true;
            } else {
                self.drafts.focus_pending = true;
            }
            return;
        }
        let changing = self.composer_mode_changing();
        let placement = popup.read_with(cx, |popup, _| popup.placement());
        let data = Self::popup_data_with(view, changing, placement);
        popup.update(cx, |popup, cx| popup.refresh(data, cx));
    }
}
