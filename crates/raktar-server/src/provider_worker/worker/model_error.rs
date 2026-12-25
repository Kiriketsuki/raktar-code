//! Spec 05 E20, B130 and B131: started-thread check and cleaned model error text.

use raktar_core::DecisionState;
use raktar_messages::FailureItem;
use raktar_provider_acp::AcpError;

use super::super::policy;
use super::state::failure;
use crate::command_task::CommandHandle;

const TAG_MODEL_NOT_ADVERTISED: &str = "model-not-advertised";
const EVENT_STARTED_THREAD_CHECK_FAILED: &str = "provider_worker_started_thread_check_failed";

/// Build the cleaned E20 failure item for a model and thread (spec 05 E20, B130, B131).
pub(super) async fn model_error_failure(
    commands: Option<&CommandHandle>,
    worker_id: &str,
    thread_id: &str,
    model: &str,
) -> FailureItem {
    let started = is_started_thread(commands, worker_id, thread_id).await;
    model_not_advertised_failure(model, started)
}

/// Format and clean the E20 failure item for a model given whether the thread has started.
pub(super) fn model_not_advertised_failure(model: &str, thread_started: bool) -> FailureItem {
    let cleaned_model = policy::clean_agent_text(model);
    let raw = if thread_started {
        AcpError::started_thread_model_message(&cleaned_model)
    } else {
        AcpError::unstarted_thread_model_message(&cleaned_model)
    };
    let message = policy::clean_error_message(&raw);
    failure(TAG_MODEL_NOT_ADVERTISED, &message)
}

async fn is_started_thread(
    commands: Option<&CommandHandle>,
    worker_id: &str,
    thread_id: &str,
) -> bool {
    let Some(commands) = commands else {
        return false;
    };
    match commands.decision_state().await {
        Ok(state) => thread_has_started_turn(&state, thread_id),
        Err(error) => {
            tracing::warn!(
                component = crate::logging::COMPONENT,
                event = EVENT_STARTED_THREAD_CHECK_FAILED,
                error_tag = error.tag(),
                worker_id = worker_id,
                message = "could not read decision state for model error"
            );
            // Fall back to the unstarted-thread text when decision state is unavailable.
            false
        }
    }
}

fn thread_has_started_turn(state: &DecisionState, thread_id: &str) -> bool {
    state
        .thread_runs(thread_id)
        .iter()
        .any(|run| run.started_at.is_some())
}

#[cfg(test)]
mod tests {
    use raktar_core::{
        LOCAL_PROVIDER_ID, PERMISSION_MODE_UNRESTRICTED, RUN_CREATED_EVENT, THREAD_CREATED_EVENT,
        THREAD_STATUS_CANCELLED, THREAD_STATUS_FAILED, THREAD_STATUS_IDLE, WORK_STYLE_NORMAL,
        apply, thread_stream,
    };
    use raktar_messages::{Event, RunRecord, ThreadRecord, ToValue};

    use super::*;

    const TEST_TIME: &str = "2027-01-01T00:00:00Z";
    const TEST_THREAD_ID: &str = "thread-e20";

    fn apply_run(
        state: DecisionState,
        run_id: &str,
        ordinal: u64,
        status: &str,
        started_at: Option<&str>,
        completed_at: Option<&str>,
    ) -> DecisionState {
        let run = RunRecord {
            run_id: run_id.to_string(),
            thread_id: TEST_THREAD_ID.to_string(),
            ordinal,
            user_message_id: format!("msg-{run_id}"),
            status: status.to_string(),
            current_attempt: None,
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: "b".to_string(),
            requested_at: TEST_TIME.to_string(),
            started_at: started_at.map(str::to_string),
            completed_at: completed_at.map(str::to_string),
            on_hold: false,
            stop_requested_at: None,
            queued_message: None,
            steer_when_running: false,
        };
        let event = Event {
            event_sequence: 0,
            event_id: format!("evt-{run_id}"),
            command_id: None,
            stream: thread_stream(TEST_THREAD_ID),
            stream_position: ordinal + 1,
            event_type: RUN_CREATED_EVENT.to_string(),
            occurred_at: TEST_TIME.to_string(),
            run_id: Some(run_id.to_string()),
            turn_step_id: None,
            payload: run.to_value(),
        };
        apply(state, &event).expect("apply run event")
    }

    fn seeded_thread_state() -> DecisionState {
        let thread = ThreadRecord {
            thread_id: TEST_THREAD_ID.to_string(),
            project_id: "project-1".to_string(),
            title: "Thread".to_string(),
            status: THREAD_STATUS_IDLE.to_string(),
            provider: LOCAL_PROVIDER_ID.to_string(),
            model: "b".to_string(),
            permission_mode: PERMISSION_MODE_UNRESTRICTED.to_string(),
            work_style: WORK_STYLE_NORMAL.to_string(),
            retired: false,
            retired_at: None,
            created_at: TEST_TIME.to_string(),
            updated_at: TEST_TIME.to_string(),
            last_visited_at: None,
            deleted_at: None,
        };
        let event = Event {
            event_sequence: 0,
            event_id: "evt-thread".to_string(),
            command_id: None,
            stream: thread_stream(TEST_THREAD_ID),
            stream_position: 1,
            event_type: THREAD_CREATED_EVENT.to_string(),
            occurred_at: TEST_TIME.to_string(),
            run_id: None,
            turn_step_id: None,
            payload: thread.to_value(),
        };
        apply(DecisionState::default(), &event).expect("apply thread event")
    }

    #[test]
    fn e20_b130_b131_model_not_advertised_failure_formats_and_cleans() {
        let unstarted = model_not_advertised_failure("alpha", false);
        assert_eq!(unstarted.tag, TAG_MODEL_NOT_ADVERTISED);
        assert_eq!(
            unstarted.message,
            "The agent does not offer model alpha. Choose another model."
        );

        let started = model_not_advertised_failure("alpha", true);
        assert_eq!(started.tag, TAG_MODEL_NOT_ADVERTISED);
        assert_eq!(
            started.message,
            "The agent does not offer model alpha. Start a new thread with another model, or set the agent that offers this model."
        );

        let dirty = model_not_advertised_failure(
            "m\u{0001}x sk-secret-1 Bearer tok-1 https://u:p@host.test/p?q=1#f",
            true,
        );
        assert!(dirty.message.contains("m x"));
        assert!(dirty.message.contains("https://host.test/p"));
        for secret in ["\u{0001}", "sk-secret-1", "tok-1", "u:p", "q=1", "#f"] {
            assert!(!dirty.message.contains(secret), "leaked {secret}");
        }
    }

    #[test]
    fn e20_thread_has_started_turn_ignores_ended_unstarted_runs() {
        let state = seeded_thread_state();
        let state = apply_run(
            state,
            "run-cancelled",
            1,
            THREAD_STATUS_CANCELLED,
            None,
            Some(TEST_TIME),
        );
        let state = apply_run(
            state,
            "run-failed-start",
            2,
            THREAD_STATUS_FAILED,
            None,
            Some(TEST_TIME),
        );
        assert!(!thread_has_started_turn(&state, TEST_THREAD_ID));

        let state = apply_run(
            state,
            "run-started",
            3,
            THREAD_STATUS_FAILED,
            Some(TEST_TIME),
            Some(TEST_TIME),
        );
        assert!(thread_has_started_turn(&state, TEST_THREAD_ID));
    }
}
