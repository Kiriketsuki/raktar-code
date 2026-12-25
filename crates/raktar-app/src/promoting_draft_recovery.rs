//! Recovery rules for a draft in Promoting after an app restart.
//! Spec 10 B31 and B32, spec 14 B167 and B168.

use std::collections::BTreeSet;

use raktar_client::ThreadPhase;
use serde_json::Value;

use crate::local_state::{Draft, LocalState, remove_draft, revert_draft_promotion};
use crate::thread_data::ThreadData;

const RUNS_FIELD: &str = "runs";
const ITEMS_FIELD: &str = "items";
const ITEM_ID_FIELD: &str = "item_id";
const QUEUED_MESSAGE_FIELD: &str = "queued_message";
const MESSAGE_ID_FIELD: &str = "message_id";

/// One draft loaded from disk in the Promoting state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromotingDraft {
    pub draft_id: String,
    pub environment_id: String,
    pub thread_id: String,
    pub first_message_id: Option<String>,
}

/// The server answer about the thread of a promoting draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromotingAnswer {
    /// The thread shows the first message or a run. B31 removes the draft.
    HasMessageOrRun,
    /// The server does not know the thread. B168 restores the draft to Saved.
    UnknownThread,
    /// No clear answer yet. The draft stays in Promoting.
    NoAnswerYet,
}

/// One background action of the recovery rule. No action changes the open route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromotingRecoveryAction {
    RequestThread {
        draft_id: String,
        environment_id: String,
        thread_id: String,
    },
    Complete {
        draft_id: String,
    },
    Restore {
        draft_id: String,
    },
}

/// Pure state of the promoting draft recovery after one app restart.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PromotingRecovery {
    requested: BTreeSet<String>,
}

impl PromotingRecovery {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the server once for the thread of each promoting draft after live data arrives.
    pub fn on_live_data(
        &mut self,
        state: &LocalState,
        environment_id: &str,
        is_live: bool,
    ) -> Vec<PromotingRecoveryAction> {
        if !is_live {
            return Vec::new();
        }
        let mut actions = Vec::new();
        for promoting in promoting_drafts_for_environment(state, environment_id) {
            if !self.requested.insert(promoting.draft_id.clone()) {
                continue;
            }
            actions.push(PromotingRecoveryAction::RequestThread {
                draft_id: promoting.draft_id,
                environment_id: promoting.environment_id,
                thread_id: promoting.thread_id,
            });
        }
        actions
    }

    /// Apply the server answer for one thread. The answer changes no route.
    pub fn on_thread_answer(
        &mut self,
        state: &LocalState,
        environment_id: &str,
        thread_id: &str,
        answer: PromotingAnswer,
    ) -> Vec<PromotingRecoveryAction> {
        let Some(promoting) = promoting_drafts_for_environment(state, environment_id)
            .into_iter()
            .find(|draft| draft.thread_id == thread_id)
        else {
            return Vec::new();
        };
        let draft_id = promoting.draft_id.clone();
        match answer {
            PromotingAnswer::HasMessageOrRun => {
                vec![PromotingRecoveryAction::Complete { draft_id }]
            }
            PromotingAnswer::UnknownThread => {
                vec![PromotingRecoveryAction::Restore { draft_id }]
            }
            PromotingAnswer::NoAnswerYet => {
                self.requested.remove(&draft_id);
                Vec::new()
            }
        }
    }
}

/// Promoting drafts loaded from disk that wait for a server lookup. Spec 14 B167, B168.
pub fn promoting_drafts_for_environment(
    state: &LocalState,
    environment_id: &str,
) -> Vec<PromotingDraft> {
    state
        .drafts
        .values()
        .filter_map(promoting_draft)
        .filter(|draft| draft.environment_id == environment_id)
        .collect()
}

/// Read one promoting draft loaded from disk. Sends of this run are left out. B167.
pub fn promoting_draft(draft: &Draft) -> Option<PromotingDraft> {
    if draft.promotion_started_this_run {
        return None;
    }
    let target = draft.promotion_target.as_ref()?;
    Some(PromotingDraft {
        draft_id: draft.draft_id.clone(),
        environment_id: draft.environment_id.clone(),
        thread_id: target.thread_id.clone(),
        first_message_id: draft.first_message_id.clone(),
    })
}

/// Read the server answer from one loaded thread. Spec 10 B31 and spec 14 B168.
pub fn thread_answer(thread: &ThreadData, first_message_id: Option<&str>) -> PromotingAnswer {
    if thread.absent || thread.phase == ThreadPhase::Deleted {
        return PromotingAnswer::UnknownThread;
    }
    projection_answer(thread.content(), first_message_id)
}

/// Answer from one thread projection. Spec 10 B31 and spec 14 B168.
pub fn projection_answer(
    projection: Option<&Value>,
    first_message_id: Option<&str>,
) -> PromotingAnswer {
    if projection_shows_message_or_run(projection, first_message_id) {
        PromotingAnswer::HasMessageOrRun
    } else {
        PromotingAnswer::NoAnswerYet
    }
}

pub fn projection_shows_message_or_run(
    projection: Option<&Value>,
    first_message_id: Option<&str>,
) -> bool {
    let Some(projection) = projection else {
        return false;
    };
    let runs = projection.get(RUNS_FIELD).and_then(Value::as_array);
    if runs.is_some_and(|runs| !runs.is_empty()) {
        return true;
    }
    let Some(message_id) = first_message_id else {
        return false;
    };
    if projection
        .get(ITEMS_FIELD)
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items
                .iter()
                .any(|item| item.get(ITEM_ID_FIELD).and_then(Value::as_str) == Some(message_id))
        })
    {
        return true;
    }
    runs.is_some_and(|runs| {
        runs.iter().any(|run| {
            run.get(QUEUED_MESSAGE_FIELD)
                .and_then(|queued| queued.get(MESSAGE_ID_FIELD))
                .and_then(Value::as_str)
                == Some(message_id)
        })
    })
}

/// Apply one recovery action to the saved local state.
pub fn apply_promoting_action(state: LocalState, action: &PromotingRecoveryAction) -> LocalState {
    match action {
        PromotingRecoveryAction::RequestThread { .. } => state,
        PromotingRecoveryAction::Complete { draft_id } => remove_draft(state, draft_id),
        PromotingRecoveryAction::Restore { draft_id } => revert_draft_promotion(state, draft_id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_state::{PromotionTarget, put_draft};
    use serde_json::json;
    use std::sync::Arc;

    const ENV: &str = "env-1";
    const THREAD: &str = "thread-new";
    const DRAFT: &str = "draft-1";
    const MESSAGE: &str = "message-1";
    const FIRST_TEXT: &str = "first text";

    fn promoting(started_this_run: bool) -> Draft {
        Draft {
            draft_id: DRAFT.to_string(),
            environment_id: ENV.to_string(),
            project_id: "project-1".to_string(),
            created_at_ms: 1,
            text: FIRST_TEXT.to_string(),
            configured_provider: Some("provider-1".to_string()),
            model: Some("model-1".to_string()),
            permission_mode: Some("ask_first".to_string()),
            promotion_target: Some(PromotionTarget {
                environment_id: ENV.to_string(),
                thread_id: THREAD.to_string(),
            }),
            first_message_id: Some(MESSAGE.to_string()),
            promotion_started_this_run: started_this_run,
        }
    }

    fn state() -> LocalState {
        put_draft(LocalState::default(), promoting(false))
    }

    fn thread_data(projection: Value) -> ThreadData {
        ThreadData {
            environment_id: None,
            thread_id: THREAD.to_string(),
            revision: 1,
            phase: ThreadPhase::Live,
            has_projection: true,
            failure: None,
            absent: false,
            title: None,
            note: None,
            projection: Some(Arc::new(projection)),
            item_overrides: None,
        }
    }

    #[test]
    fn b168_restart_promoting_draft_asks_for_thread_once_when_live() {
        let state = state();
        let mut recovery = PromotingRecovery::new();
        assert!(recovery.on_live_data(&state, ENV, false).is_empty());
        let actions = recovery.on_live_data(&state, ENV, true);
        assert_eq!(
            actions,
            vec![PromotingRecoveryAction::RequestThread {
                draft_id: DRAFT.to_string(),
                environment_id: ENV.to_string(),
                thread_id: THREAD.to_string(),
            }]
        );
        assert!(recovery.on_live_data(&state, ENV, true).is_empty());
    }

    #[test]
    fn b168_b32_three_answers_complete_restore_or_wait() {
        let state = state();
        let mut recovery = PromotingRecovery::new();
        let waiting = recovery.on_thread_answer(&state, ENV, THREAD, PromotingAnswer::NoAnswerYet);
        assert!(waiting.is_empty());

        let complete =
            recovery.on_thread_answer(&state, ENV, THREAD, PromotingAnswer::HasMessageOrRun);
        assert_eq!(
            complete,
            vec![PromotingRecoveryAction::Complete {
                draft_id: DRAFT.to_string()
            }]
        );
        let done = apply_promoting_action(state.clone(), &complete[0]);
        assert!(done.drafts.is_empty());

        let restore =
            recovery.on_thread_answer(&state, ENV, THREAD, PromotingAnswer::UnknownThread);
        assert_eq!(
            restore,
            vec![PromotingRecoveryAction::Restore {
                draft_id: DRAFT.to_string()
            }]
        );
        let saved = apply_promoting_action(state.clone(), &restore[0]);
        let draft = saved.drafts.get(DRAFT).expect("draft returns to Saved");
        assert_eq!(draft.text, FIRST_TEXT);
        assert_eq!(draft.configured_provider.as_deref(), Some("provider-1"));
        assert_eq!(draft.model.as_deref(), Some("model-1"));
        assert_eq!(draft.permission_mode.as_deref(), Some("ask_first"));
        assert!(draft.promotion_target.is_none());
        assert!(draft.first_message_id.is_none());
        assert!(!draft.promotion_started_this_run);
    }

    #[test]
    fn b31_b168_thread_answer_reads_message_run_queued_or_absence() {
        let absent = ThreadData {
            absent: true,
            has_projection: false,
            projection: None,
            ..thread_data(json!({}))
        };
        assert_eq!(
            thread_answer(&absent, Some(MESSAGE)),
            PromotingAnswer::UnknownThread
        );
        let deleted = ThreadData {
            phase: ThreadPhase::Deleted,
            ..thread_data(json!({}))
        };
        assert_eq!(
            thread_answer(&deleted, Some(MESSAGE)),
            PromotingAnswer::UnknownThread
        );
        let empty = thread_data(json!({"items": [], "runs": []}));
        assert_eq!(
            thread_answer(&empty, Some(MESSAGE)),
            PromotingAnswer::NoAnswerYet
        );
        let item = thread_data(json!({"items": [{"item_id": MESSAGE}], "runs": []}));
        assert_eq!(
            thread_answer(&item, Some(MESSAGE)),
            PromotingAnswer::HasMessageOrRun
        );
        let queued = thread_data(json!({
            "items": [],
            "runs": [{"queued_message": {"message_id": MESSAGE}}]
        }));
        assert_eq!(
            thread_answer(&queued, Some(MESSAGE)),
            PromotingAnswer::HasMessageOrRun
        );
        let run = thread_data(json!({"items": [], "runs": [{"run_id": "r1"}]}));
        assert_eq!(thread_answer(&run, None), PromotingAnswer::HasMessageOrRun);
        let other = thread_data(json!({"items": [{"item_id": "other"}], "runs": []}));
        assert_eq!(
            thread_answer(&other, Some(MESSAGE)),
            PromotingAnswer::NoAnswerYet
        );
    }

    #[test]
    fn b167_send_of_this_run_is_never_touched_by_the_start_rule() {
        let state = put_draft(LocalState::default(), promoting(true));
        let mut recovery = PromotingRecovery::new();
        assert!(recovery.on_live_data(&state, ENV, true).is_empty());
        assert!(
            recovery
                .on_thread_answer(&state, ENV, THREAD, PromotingAnswer::UnknownThread)
                .is_empty()
        );
        assert!(
            recovery
                .on_thread_answer(&state, ENV, THREAD, PromotingAnswer::HasMessageOrRun)
                .is_empty()
        );
    }

    #[test]
    fn b168_dropped_lookup_asks_again_on_next_live_data() {
        let state = put_draft(LocalState::default(), promoting(false));
        let mut recovery = PromotingRecovery::new();
        assert_eq!(recovery.on_live_data(&state, ENV, true).len(), 1);
        assert!(
            recovery
                .on_thread_answer(&state, ENV, THREAD, PromotingAnswer::NoAnswerYet)
                .is_empty()
        );
        let actions = recovery.on_live_data(&state, ENV, true);
        assert_eq!(actions.len(), 1);
        assert!(matches!(
            actions[0],
            PromotingRecoveryAction::RequestThread { .. }
        ));
    }

    #[test]
    fn b168_only_the_environment_and_draft_of_the_answer_change() {
        let mut other_env = promoting(false);
        other_env.draft_id = "draft-2".to_string();
        other_env.environment_id = "env-2".to_string();
        let mut saved = promoting(false);
        saved.draft_id = "draft-3".to_string();
        saved.promotion_target = None;
        let mut state = put_draft(state(), other_env);
        state = put_draft(state, saved);
        let mut recovery = PromotingRecovery::new();
        let actions = recovery.on_live_data(&state, ENV, true);
        assert_eq!(actions.len(), 1);
        let restore =
            recovery.on_thread_answer(&state, ENV, THREAD, PromotingAnswer::UnknownThread);
        let next = apply_promoting_action(state.clone(), &restore[0]);
        assert_eq!(next.drafts.get("draft-2"), state.drafts.get("draft-2"));
        assert_eq!(next.drafts.get("draft-3"), state.drafts.get("draft-3"));
        let draft = next.drafts.get(DRAFT).expect("draft restored");
        assert!(draft.promotion_target.is_none());
    }

    #[test]
    fn b30_b168_recovery_actions_are_background_and_change_no_route() {
        let state = state();
        let mut recovery = PromotingRecovery::new();
        let complete =
            recovery.on_thread_answer(&state, ENV, THREAD, PromotingAnswer::HasMessageOrRun);
        let restore =
            recovery.on_thread_answer(&state, ENV, THREAD, PromotingAnswer::UnknownThread);
        for action in complete.iter().chain(restore.iter()) {
            match action {
                PromotingRecoveryAction::Complete { .. }
                | PromotingRecoveryAction::Restore { .. } => {}
                PromotingRecoveryAction::RequestThread { .. } => {
                    panic!("answer must not request a route thread")
                }
            }
        }
        let request = recovery.on_live_data(&state, ENV, true);
        assert!(matches!(
            request.as_slice(),
            [PromotingRecoveryAction::RequestThread { .. }]
        ));
    }
}
