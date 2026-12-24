//! New thread shortcut rules of spec 08 B29, B30, E8 and E9.

use std::collections::BTreeMap;

use gpui::{Context, Window, actions};

use crate::catalog_data::CatalogData;
use crate::home_route::pick_project;
use crate::local_state::Draft;
use crate::main_window::{AppRuntime, MainWindow};
use crate::notices::{Notice, NoticeKind};
use crate::route_view::Route;
use crate::texts;

actions!(new_thread, [NewThread]);

pub fn new_thread_failed_notice(reason: &str) -> Notice {
    Notice::timed(
        "new-thread-failed",
        NoticeKind::Error,
        format!("{}{}", texts::NEW_THREAD_OPEN_ERROR_TEXT, reason),
    )
}

pub fn new_thread_allowed(
    app_shown: bool,
    fatal_shown: bool,
    modal_open: bool,
    has_project: bool,
) -> bool {
    app_shown && !fatal_shown && !modal_open && has_project
}

pub fn new_thread_project_id(
    route: &Route,
    catalog: &CatalogData,
    drafts: &BTreeMap<String, Draft>,
) -> Option<String> {
    if let Some(project_id) = current_project_id(route, catalog, drafts)
        && catalog.project(&project_id).is_some()
    {
        return Some(project_id);
    }
    pick_project(catalog).map(|pick| pick.project_id)
}

fn current_project_id(
    route: &Route,
    catalog: &CatalogData,
    drafts: &BTreeMap<String, Draft>,
) -> Option<String> {
    match route {
        Route::Thread { thread_id, .. } => {
            catalog.thread(thread_id).map(|row| row.project_id.clone())
        }
        Route::Draft { draft_id } => drafts.get(draft_id).map(|draft| draft.project_id.clone()),
        Route::Home | Route::Unknown => None,
    }
}

impl MainWindow {
    pub(crate) fn on_new_thread_action(
        &mut self,
        _: &NewThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fatal_shown = cx
            .try_global::<AppRuntime>()
            .is_some_and(|runtime| runtime.fatal_shown);
        let modal_open = {
            let parts = self.open_parts.read(cx);
            let overlay_only = self.frame.overlay_open() && parts.len() == 1;
            !parts.is_empty() && !overlay_only
        };
        let project_id = cx.try_global::<AppRuntime>().and_then(|runtime| {
            new_thread_project_id(
                self.view.route(),
                self.view.catalog(),
                &runtime.state_writer.state().drafts,
            )
        });
        if !new_thread_allowed(
            self.app_shown,
            fatal_shown,
            modal_open,
            project_id.is_some(),
        ) {
            return;
        }
        let Some(project_id) = project_id else {
            return;
        };
        let draft_id = match self.open_project_draft(&project_id, cx) {
            Ok(draft_id) => draft_id,
            Err(reason) => {
                let notice = new_thread_failed_notice(&reason);
                self.drafts.push_notice(notice);
                return;
            }
        };
        self.open_route(Route::Draft { draft_id }, window, cx);
    }
}
