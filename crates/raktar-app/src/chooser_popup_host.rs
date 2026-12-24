//! Main window wiring of the open chooser list, its placement and refresh. Spec 10 B11, B79.

use gpui::{App, ClickEvent, Context, Div, Window};

use crate::chooser_model::ChooserViewModel;
use crate::chooser_texts;
use crate::chooser_view::{
    BelowModeRowTargets, PopupAnchor, PopupContent, PopupData, render_below_mode_row,
};
use crate::composer_row_layout::{
    PopupPlacement, below_mode_popup_placement, composer_row_layout, row_popup_placement,
};
use crate::control_look::window_focus_origin;
use crate::draft_model::{draft_composer_block_height, draft_composer_top};
use crate::main_window::MainWindow;
use crate::permission_mode_view::ModePlacement;
use crate::route_view::Route;
use crate::theme::{
    COMPOSER_BANNER_HEIGHT, COMPOSER_ROW_HEIGHT, CONTENT_GAP, TOP_BAR_HEIGHT, Theme,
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

    fn popup_placement(
        &self,
        anchor: PopupAnchor,
        mode_count: usize,
        window: &Window,
        cx: &App,
    ) -> PopupPlacement {
        let window_height = window.viewport_size().height.as_f32();
        let field_height = self
            .drafts
            .composer
            .as_ref()
            .map(|composer| composer.read_with(cx, |composer, cx| composer.height(cx)))
            .unwrap_or(0.0);
        let top_limit = TOP_BAR_HEIGHT + self.top_notice_height();
        let field_top = match self.view.route() {
            Route::Draft { .. } => {
                let area_height = (window_height - top_limit).max(0.0);
                let block_height = draft_composer_block_height(field_height, false, true, true);
                let banner_height = if self.notice_view.is_some() {
                    COMPOSER_BANNER_HEIGHT
                } else {
                    0.0
                };
                top_limit
                    + draft_composer_top(area_height, window_height, block_height + banner_height)
            }
            Route::Thread { .. } => {
                window_height - CONTENT_GAP - COMPOSER_ROW_HEIGHT - CONTENT_GAP - field_height
            }
            Route::Home | Route::Unknown => TOP_BAR_HEIGHT,
        };
        if anchor == PopupAnchor::BelowMode {
            let control_top =
                field_top + field_height + CONTENT_GAP + COMPOSER_ROW_HEIGHT + CONTENT_GAP;
            return below_mode_popup_placement(
                control_top,
                window_height,
                top_limit,
                mode_count,
                self.notice_view.is_some(),
            );
        }
        row_popup_placement(field_top, field_height, TOP_BAR_HEIGHT)
    }

    pub(crate) fn draft_below_mode_row(
        &self,
        theme: &Theme,
        view: &ChooserViewModel,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let layout = composer_row_layout(width, view.mode_placement);
        if layout.below_mode_width <= 0.0 {
            return None;
        }
        let popup = (self.composer.chooser_anchor == PopupAnchor::BelowMode)
            .then(|| self.composer.popup.clone())
            .flatten();
        let changing = self.composer_mode_changing();
        let mode_click = Box::new(cx.listener(
            |this: &mut MainWindow, _: &ClickEvent, window, cx| {
                this.open_mode_chooser(window, cx);
            },
        ));
        let targets = BelowModeRowTargets {
            mode_changing: changing,
            popup,
            mode_focus: self.composer.mode_focus.clone(),
            focus_origin: window_focus_origin(window, cx),
            mode_click,
        };
        render_below_mode_row(theme, view, layout, targets)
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
        let placement =
            self.popup_placement(PopupAnchor::Chooser, view.mode_rows.len(), window, cx);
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
        let anchor = if view.mode_placement == ModePlacement::BelowComposer {
            PopupAnchor::BelowMode
        } else {
            PopupAnchor::Mode
        };
        let placement = self.popup_placement(anchor, view.mode_rows.len(), window, cx);
        let content = PopupContent {
            data: Self::popup_data_with(view, changing, placement),
            return_focus: focus,
        };
        popup.update(cx, |popup, cx| popup.open_modes(content, window, cx));
        self.composer.chooser_route = self.chooser_route_key();
        self.composer.chooser_anchor = anchor;
    }

    pub(crate) fn sync_chooser_popup(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = self.composer.popup.clone() else {
            return;
        };
        if !popup.read_with(cx, |popup, _| popup.is_open()) {
            self.composer.chooser_route = None;
            self.composer.chooser_anchor = PopupAnchor::Chooser;
            return;
        }
        let route = self.chooser_route_key();
        if route.is_none() || route != self.composer.chooser_route {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            self.composer.chooser_anchor = PopupAnchor::Chooser;
            return;
        }
        let Some(view) = self.chooser_view_model(cx) else {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            self.composer.chooser_anchor = PopupAnchor::Chooser;
            return;
        };
        if view.controls_locked {
            popup.update(cx, |popup, cx| popup.close_on_route_change(cx));
            self.composer.chooser_route = None;
            self.composer.chooser_anchor = PopupAnchor::Chooser;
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
