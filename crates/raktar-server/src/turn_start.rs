//! Read the turn start inputs from the current state when a turn starts.

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, CoreError, DecisionState, QueuedAction, RunError,
    START_TURN_ACTION_KIND, STEER_ACTION_KIND, decode_start_turn_ids, decode_steer_turn_ids,
    read_activity_item_record, turn_start_request, turn_steer_restart_request,
};
use raktar_messages::TurnStartRequest;

use crate::store_task::{StoreHandle, StoreTaskError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnStartError {
    Store(StoreTaskError),
    Core(CoreError),
}

impl TurnStartError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Store(error) => error.tag(),
            Self::Core(_) => "turn-start-inputs-invalid",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Store(error) => error.message(),
            Self::Core(_) => "the turn start inputs could not be read",
        }
    }
}

/// Resolve a queued turn start action from the store and the current state.
pub async fn resolve_turn_start(
    store: &StoreHandle,
    state: &DecisionState,
    action: &QueuedAction,
) -> Result<TurnStartRequest, TurnStartError> {
    if action.kind != START_TURN_ACTION_KIND {
        return Err(TurnStartError::Core(CoreError::Run(
            RunError::MalformedStartAction,
        )));
    }
    let ids = decode_start_turn_ids(&action.request_body).map_err(TurnStartError::Core)?;
    let record_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &ids.user_message_id)
        .await
        .map_err(TurnStartError::Store)?;
    let record_text = record_text.ok_or(TurnStartError::Core(CoreError::Run(
        RunError::MessageNotFound,
    )))?;
    let item = read_activity_item_record(&record_text).map_err(TurnStartError::Core)?;
    turn_start_request(state, &ids, &item).map_err(TurnStartError::Core)
}

/// Resolve a queued steer restart action from the store and the current state.
pub async fn resolve_turn_steer_restart(
    store: &StoreHandle,
    state: &DecisionState,
    action: &QueuedAction,
) -> Result<TurnStartRequest, TurnStartError> {
    if action.kind != STEER_ACTION_KIND {
        return Err(TurnStartError::Core(CoreError::Run(
            RunError::MalformedStartAction,
        )));
    }
    let ids = decode_steer_turn_ids(&action.request_body).map_err(TurnStartError::Core)?;
    let record_text = store
        .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &ids.user_message_id)
        .await
        .map_err(TurnStartError::Store)?;
    let record_text = record_text.ok_or(TurnStartError::Core(CoreError::Run(
        RunError::MessageNotFound,
    )))?;
    let item = read_activity_item_record(&record_text).map_err(TurnStartError::Core)?;
    turn_steer_restart_request(state, &ids, &item).map_err(TurnStartError::Core)
}
