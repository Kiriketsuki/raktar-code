//! Wiring of the add project step of spec 07 B41 to B50 to the main window.

use std::sync::Arc;

use gpui::{Context, Entity, Window};

use crate::add_step_model::{
    AddStepEnvironment, AddStepEvent, ExistingProjectAction, ProjectWorkspace,
    existing_project_action, project_workspaces, refusal_notice,
};
use crate::add_step_view::AddStepView;
use crate::main_window::{AppRuntime, MainWindow};
use crate::notices::Notice;
use crate::route_view::Route;
use raktar_client::ConnectionState;

pub fn open_add_project(view: &mut MainWindow, window: &mut Window, cx: &mut Context<MainWindow>) {
    view.sync_add_step_environment(cx);
    let step = view.add_step.clone();
    step.update(cx, |step, cx| step.open(window, cx));
}

impl MainWindow {
    pub fn add_step(&self) -> Entity<AddStepView> {
        self.add_step.clone()
    }

    pub(crate) fn install_add_step_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project_create = cx
            .try_global::<AppRuntime>()
            .and_then(|runtime| runtime.shell.as_ref())
            .map(|shell| shell.project_create_handle());
        if let Some(handle) = project_create {
            self.add_step
                .update(cx, |step, _| step.set_call(Arc::new(handle)));
        }
        let subscription = cx.subscribe_in(
            &self.add_step,
            window,
            |this, _step, event: &AddStepEvent, window, cx| {
                this.on_add_step_event(event.clone(), window, cx);
            },
        );
        self._subscriptions.push(subscription);
    }

    pub(crate) fn sync_add_step_environment(&self, cx: &mut Context<Self>) {
        let env = environment_for(self, cx);
        self.add_step.update(cx, |step, cx| {
            if step.refresh_environment(env) {
                cx.notify();
            }
        });
    }

    pub(crate) fn poll_add_step(&self, cx: &mut Context<Self>) {
        self.add_step.update(cx, |step, cx| step.poll(cx));
    }

    fn on_add_step_event(
        &mut self,
        event: AddStepEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AddStepEvent::Notice(notice) => {
                self.show_notice(notice, window, cx);
            }
            AddStepEvent::ExistingProject { project_id } => {
                self.open_existing_project(&project_id, window, cx);
            }
            AddStepEvent::Created { project_id } => {
                if self.view.route() == &Route::Home {
                    self.open_project_draft_route(&project_id, window, cx);
                }
            }
        }
    }

    fn open_existing_project(
        &mut self,
        project_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match existing_project_action(self.view.catalog(), project_id) {
            ExistingProjectAction::OpenThread { thread_id } => {
                let environment_id = self.state.connection.identity.clone().unwrap_or_default();
                self.open_route(
                    Route::Thread {
                        environment_id,
                        thread_id,
                    },
                    window,
                    cx,
                );
            }
            ExistingProjectAction::OpenDraft { project_id } => {
                self.open_project_draft_route(&project_id, window, cx);
            }
        }
    }

    fn open_project_draft_route(
        &mut self,
        project_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.open_project_draft(project_id, cx) {
            Ok(draft_id) => self.replace_route(Route::Draft { draft_id }, window, cx),
            Err(message) => {
                let notice = refusal_notice("draft-open-failed", None, None, &message);
                self.show_notice(notice, window, cx);
            }
        }
    }

    fn show_notice(&mut self, _notice: Notice, _window: &mut Window, _cx: &mut Context<Self>) {
        // The main window gains its timed notice list with the settings screen.
        // Connect this call to that list in one line after the merge.
    }
}

fn environment_for(view: &MainWindow, cx: &Context<MainWindow>) -> AddStepEnvironment {
    let current = view
        .add_step
        .read_with(cx, |step, _| step.model().environment().clone());
    let platform = current.platform;
    let can_operate = current.can_operate;
    let home_folder = current.home_folder.or_else(|| {
        raktar_launch::home_folder()
            .ok()
            .map(|folder| folder.to_string_lossy().into_owned())
    });
    let catalog = view.view.catalog();
    let projects: Vec<ProjectWorkspace> = project_workspaces(catalog);
    let connected = view.state.connection.state == ConnectionState::Connected;
    AddStepEnvironment {
        platform,
        home_folder,
        connected,
        can_operate,
        open_project_root: open_project_root(view, cx),
        projects,
    }
}

fn open_project_root(view: &MainWindow, cx: &Context<MainWindow>) -> Option<String> {
    let catalog = view.view.catalog();
    let project_id = match view.view.route() {
        Route::Thread { thread_id, .. } => catalog
            .thread(thread_id)
            .map(|thread| thread.project_id.clone()),
        Route::Draft { draft_id } => cx.try_global::<AppRuntime>().and_then(|runtime| {
            runtime
                .state_writer
                .state()
                .drafts
                .get(draft_id)
                .map(|draft| draft.project_id.clone())
        }),
        Route::Home | Route::Unknown => None,
    }?;
    catalog
        .project(&project_id)
        .map(|project| project.workspace_root.clone())
        .filter(|root| !root.is_empty())
}
