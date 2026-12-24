//! Main window wiring for the first send of a draft. Spec 10 B28 to B32.

use std::sync::Arc;

use raktar_client::{
    ConnectionState, CreateThreadInput, CreateThreadMessage, CreateThreadReply, ThreadPhase,
};
use serde_json::Value;

use crate::app_lifecycle::{
    has_shell, local_state, set_drafts, set_thread_text, start_create_thread,
};
use crate::client_ids::{new_thread_id, random_id_source};
use crate::composer_host::CreateThreadCall;
use crate::composer_model::{TextCheck, text_check, trim_white_space, trimmed_send_text};
use crate::composer_send::map_send_error;
use crate::composer_texts;
use crate::draft_send_choice::{DraftSendChoice, draft_send_choice};
use crate::first_message_title::title_from_first_message;
use crate::first_send_texts;
use crate::local_state::{
    ThreadTextKey, complete_draft_promotion, revert_draft_promotion,
    set_draft_text as set_draft_text_in_state,
};
use crate::main_window::MainWindow;
use crate::notices::{Notice, NoticeEnd, NoticeKind};
use crate::promoting_draft_recovery::{
    PromotingAnswer, projection_shows_message_or_run, thread_answer,
};
use crate::route_view::Route;
use crate::send_machine::{
    ComposerNoticeSpec, DraftSendRequest, FIRST_SEND_RETRY_LIMIT, NoticeCause, SendEvent,
    SendMachine, SendOutcome, SendRequest, SendState,
};
use crate::thread_data::ThreadData;

const PROJECT_MISSING_NOTICE_ID: &str = "draft-project-missing";
const SHELL_UNAVAILABLE_MESSAGE: &str = "the shell worker is not running";

pub(crate) struct FirstSendFailure<'a> {
    pub(crate) draft_id: &'a str,
    pub(crate) key: &'a ThreadTextKey,
    pub(crate) message_id: &'a str,
    pub(crate) text: &'a str,
    pub(crate) composer_empty: bool,
    pub(crate) cause: NoticeCause,
}

impl MainWindow {
    pub fn set_create_thread_call(&mut self, call: Arc<dyn CreateThreadCall>) {
        self.composer.create_call = Some(call);
    }

    pub fn draft_send_state(&self, draft_id: &str) -> SendState {
        self.composer
            .machines
            .values()
            .find(|machine| {
                machine
                    .current_request()
                    .and_then(SendRequest::as_draft)
                    .is_some_and(|request| request.draft_id == draft_id)
            })
            .map(|machine| machine.state().clone())
            .unwrap_or(SendState::Idle)
    }

    pub fn apply_create_thread_result(
        &mut self,
        command_id: &str,
        result: Result<CreateThreadReply, raktar_client::ClientError>,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(key) = self.machine_key_for_command(command_id) else {
            return;
        };
        let draft_request = self
            .composer
            .machines
            .get(&key)
            .and_then(SendMachine::current_request)
            .and_then(SendRequest::as_draft)
            .cloned();
        let reply_projection = match &result {
            Ok(reply) => Some(reply.projection.clone()),
            Err(_) => None,
        };
        let outcome = match result {
            Ok(_) => SendOutcome::Accepted,
            Err(error) => map_send_error(&error),
        };
        let composer_empty = self.composer_empty_for_key(cx, &key);
        let actions = self.machine_mut(&key).on_event(SendEvent::CommandFinished {
            command_id: command_id.to_string(),
            outcome,
            composer_empty,
        });
        self.apply_send_actions(actions, cx);
        if let (Some(request), Some(projection)) = (draft_request, reply_projection) {
            self.finish_first_send_accepted(request, projection, cx);
        }
    }

    pub(crate) fn composer_empty_for_key(&self, cx: &gpui::App, key: &ThreadTextKey) -> bool {
        let draft_id = self
            .composer
            .machines
            .get(key)
            .and_then(SendMachine::current_request)
            .and_then(SendRequest::as_draft)
            .map(|request| request.draft_id.clone());
        if let Some(draft_id) = draft_id {
            if matches!(
                self.view.route(),
                Route::Draft { draft_id: current } if current.as_str() == draft_id
            ) {
                let Some(composer) = self.drafts.composer.as_ref() else {
                    return true;
                };
                let text = composer.read_with(cx, |composer, cx| composer.text(cx));
                return trim_white_space(&text).is_empty();
            }
            return true;
        }
        crate::app_lifecycle::thread_text_is_empty(cx, key)
    }

    pub(crate) fn on_draft_composer_send(
        &mut self,
        draft_id: String,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some((draft, choice, text)) = self.first_send_ready(&draft_id, cx) else {
            return;
        };
        let Some((thread_id, message_id, command_id)) = self.new_first_send_ids(cx) else {
            return;
        };
        let trimmed = trimmed_send_text(&text);
        let request = DraftSendRequest {
            draft_id: draft.draft_id.clone(),
            key: ThreadTextKey::new(draft.environment_id.clone(), thread_id),
            project_id: draft.project_id.clone(),
            title: title_from_first_message(&trimmed),
            provider_id: choice.provider_id,
            model: choice.model,
            permission_mode: choice.permission_mode,
            work_style: choice.work_style,
            text: trimmed,
            message_id,
            command_id,
            retries_left: FIRST_SEND_RETRY_LIMIT,
        };
        let actions = self
            .machine_mut(&request.key)
            .on_event(SendEvent::Requested(SendRequest::Draft(request)));
        self.apply_send_actions(actions, cx);
        cx.notify();
    }

    fn first_send_ready(
        &mut self,
        draft_id: &str,
        cx: &mut gpui::Context<Self>,
    ) -> Option<(crate::local_state::Draft, DraftSendChoice, String)> {
        let state = local_state(cx)?;
        let draft = state.drafts.get(draft_id).cloned()?;
        if draft.is_promoting() || self.draft_machine_sending(draft_id) {
            self.push_pending_send_notice(cx);
            return None;
        }
        let composer = self.drafts.composer.clone()?;
        let text = composer.read_with(cx, |composer, cx| composer.text(cx));
        let check = text_check(&text);
        self.drafts.text_check = check;
        if check != TextCheck::Ok || self.state.connection.state != ConnectionState::Connected {
            return None;
        }
        let choice = draft_send_choice(&draft, &self.environment).ok()?;
        if self.view.catalog().project(&draft.project_id).is_none() {
            self.push_notice(
                Notice::timed(
                    PROJECT_MISSING_NOTICE_ID,
                    NoticeKind::Error,
                    first_send_texts::DRAFT_PROJECT_UNAVAILABLE_TEXT.to_string(),
                ),
                cx,
            );
            return None;
        }
        Some((draft, choice, text))
    }

    fn new_first_send_ids(
        &mut self,
        cx: &mut gpui::Context<Self>,
    ) -> Option<(String, String, String)> {
        let (message_id, command_id) = self.new_send_ids(cx)?;
        match new_thread_id(random_id_source) {
            Ok(thread_id) => Some((thread_id, message_id, command_id)),
            Err(error) => {
                self.push_send_id_notice(error.message(), cx);
                None
            }
        }
    }

    pub(crate) fn start_create_thread_command(
        &mut self,
        command_id: String,
        request: DraftSendRequest,
        cx: &mut gpui::Context<Self>,
    ) {
        let key = request.key.clone();
        let input = create_thread_input(&request);
        let started = if has_shell(cx) {
            start_create_thread(cx, command_id.clone(), input)
        } else if let Some(call) = self.composer.create_call.clone() {
            call.start_create_thread(command_id.clone(), input);
            true
        } else {
            false
        };
        if !started {
            self.composer.deferred.push((
                key,
                command_id,
                SendOutcome::ConnectionLost {
                    reason: SHELL_UNAVAILABLE_MESSAGE.to_string(),
                },
            ));
        }
    }

    pub(crate) fn apply_first_send_failed(
        &mut self,
        failure: FirstSendFailure<'_>,
        cx: &mut gpui::Context<Self>,
    ) {
        let FirstSendFailure {
            draft_id,
            key,
            message_id,
            text,
            composer_empty,
            cause,
        } = failure;
        self.clear_early_row(key, cx);
        let on_draft = matches!(
            self.view.route(),
            Route::Draft { draft_id: current } if current.as_str() == draft_id
        );
        let new_text = if on_draft {
            self.drafts
                .composer
                .as_ref()
                .map_or(String::new(), |composer| {
                    composer.read_with(cx, |composer, cx| composer.text(cx))
                })
        } else {
            String::new()
        };
        if let Some(state) = local_state(cx) {
            let reverted = revert_draft_promotion(state, draft_id);
            let next = if on_draft && !composer_empty {
                set_draft_text_in_state(reverted, draft_id, new_text.clone())
            } else {
                reverted
            };
            set_drafts(cx, next.drafts);
        }
        if on_draft && composer_empty {
            if let Some(composer) = self.drafts.composer.clone() {
                composer.update(cx, |composer, cx| composer.restore_text(text, cx));
            }
            self.drafts.text_check = text_check(text);
        } else if on_draft {
            self.drafts.text_check = text_check(&new_text);
        }
        self.push_first_send_notice(message_id, text, composer_empty, cause, cx);
        cx.notify();
    }

    fn push_first_send_notice(
        &mut self,
        message_id: &str,
        text: &str,
        composer_empty: bool,
        cause: NoticeCause,
        cx: &mut gpui::Context<Self>,
    ) {
        let spec = ComposerNoticeSpec {
            id: String::new(),
            kind: NoticeKind::Error,
            cause,
            copy: None,
            end: NoticeEnd::AfterFiveSeconds,
        };
        let notice_text = composer_texts::notice_text(&spec);
        let notice = if composer_empty {
            Notice::timed(
                format!("send-failed-{message_id}"),
                NoticeKind::Error,
                notice_text,
            )
        } else {
            Notice::until_removed(
                format!("send-copy-{message_id}"),
                NoticeKind::Error,
                notice_text,
            )
            .with_copy(text.to_string())
        };
        self.push_notice(notice, cx);
    }

    fn finish_first_send_accepted(
        &mut self,
        request: DraftSendRequest,
        projection: Value,
        cx: &mut gpui::Context<Self>,
    ) {
        let on_draft = matches!(
            self.view.route(),
            Route::Draft { draft_id } if draft_id.as_str() == request.draft_id
        );
        if on_draft {
            let new_text = self
                .drafts
                .composer
                .as_ref()
                .map_or(String::new(), |composer| {
                    composer.read_with(cx, |composer, cx| composer.text(cx))
                });
            set_thread_text(cx, &request.key, new_text);
            self.replace_first_send_route(&request, cx);
            let data = thread_data_from_reply(&request.key, &projection);
            self.apply_thread_data(Some(data), cx);
            return;
        }
        if self.view.route().thread_id() == Some(request.key.thread_id.as_str()) {
            let data = thread_data_from_reply(&request.key, &projection);
            self.apply_thread_data(Some(data), cx);
            if projection_shows_message_or_run(Some(&projection), Some(&request.message_id)) {
                self.complete_first_send_in_background(&request, cx);
            }
            return;
        }
        self.clear_early_row(&request.key, cx);
        self.complete_first_send_in_background(&request, cx);
    }

    fn replace_first_send_route(
        &mut self,
        request: &DraftSendRequest,
        cx: &mut gpui::Context<Self>,
    ) {
        let before = self.current_thread_id();
        self.set_app_shown();
        self.view = self.view.clone().replace(Route::Thread {
            environment_id: request.key.environment_id.clone(),
            thread_id: request.key.thread_id.clone(),
        });
        self.sync_thread(before, cx);
        self.sync_composer_for_route(cx);
        cx.notify();
    }

    fn complete_first_send_in_background(
        &mut self,
        request: &DraftSendRequest,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(state) = local_state(cx) else {
            return;
        };
        let next = complete_draft_promotion(state, &request.draft_id);
        set_drafts(cx, next.drafts);
        cx.notify();
    }

    pub(crate) fn draft_machine_sending(&self, draft_id: &str) -> bool {
        self.composer.machines.values().any(|machine| {
            machine.is_sending()
                && machine
                    .current_request()
                    .and_then(SendRequest::as_draft)
                    .is_some_and(|request| request.draft_id == draft_id)
        })
    }

    pub(crate) fn complete_promoting_drafts_for_current_thread(
        &mut self,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(key) = self.current_thread_key() else {
            return;
        };
        let Some(thread) = self.view.thread().cloned() else {
            return;
        };
        let Some(state) = local_state(cx) else {
            return;
        };
        let targets: Vec<(String, Option<String>)> = state
            .drafts
            .values()
            .filter(|draft| {
                draft.promotion_target.as_ref().is_some_and(|target| {
                    target.environment_id == key.environment_id && target.thread_id == key.thread_id
                })
            })
            .map(|draft| (draft.draft_id.clone(), draft.first_message_id.clone()))
            .collect();
        let mut next = state.clone();
        let mut changed = false;
        for (draft_id, first_message_id) in targets {
            if thread_answer(&thread, first_message_id.as_deref())
                == PromotingAnswer::HasMessageOrRun
            {
                next = complete_draft_promotion(next, &draft_id);
                changed = true;
            }
        }
        if changed {
            set_drafts(cx, next.drafts);
            cx.notify();
        }
    }
}

fn create_thread_input(request: &DraftSendRequest) -> CreateThreadInput {
    CreateThreadInput {
        thread_id: Some(request.key.thread_id.clone()),
        project_id: request.project_id.clone(),
        title: request.title.clone(),
        provider_id: request.provider_id.clone(),
        model: request.model.clone(),
        permission_mode: request.permission_mode,
        work_style: request.work_style,
        first_message: Some(CreateThreadMessage {
            message_id: Some(request.message_id.clone()),
            text: request.text.clone(),
        }),
    }
}

fn thread_data_from_reply(key: &ThreadTextKey, projection: &Value) -> ThreadData {
    let title = projection
        .get("thread")
        .and_then(|thread| thread.get("title"))
        .and_then(Value::as_str)
        .map(str::to_string);
    ThreadData {
        thread_id: key.thread_id.clone(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title,
        note: None,
        projection: Some(Arc::new(projection.clone())),
        item_overrides: None,
    }
}
