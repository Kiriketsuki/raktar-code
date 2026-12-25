use raktar_messages::FailureItem;
use raktar_provider_acp::AcpError;

use super::DriverStartOutcome;
use super::model_error::model_not_advertised_failure;
use super::state::failure;

const MAX_NEW_WORKER_START_TRIES: usize = 5;
const LIVE_WORKER_START_TRIES: usize = 1;
const TAG_STARTUP_TIMEOUT: &str = "startup-timeout";

pub(super) fn max_start_tries(has_live_worker: bool) -> usize {
    if has_live_worker {
        LIVE_WORKER_START_TRIES
    } else {
        MAX_NEW_WORKER_START_TRIES
    }
}

pub(super) fn should_retry_start(retryable: bool, attempt: usize, max_tries: usize) -> bool {
    retryable && attempt < max_tries
}

pub(super) fn start_result_outcome(result: Result<(), AcpError>) -> DriverStartOutcome {
    match result {
        Ok(()) => DriverStartOutcome::Started,
        Err(AcpError::ModelNotAdvertised { model }) => DriverStartOutcome::Failed {
            error: model_not_advertised_failure(&model, false),
            retryable: false,
        },
        Err(AcpError::ModelRefused { model }) => DriverStartOutcome::Failed {
            error: model_not_advertised_failure(&model, false),
            retryable: true,
        },
        Err(error) => DriverStartOutcome::Failed {
            retryable: is_retryable_start_error(&error),
            error: acp_failure(&error),
        },
    }
}

pub(super) fn is_retryable_start_error(error: &AcpError) -> bool {
    matches!(
        error,
        AcpError::TransportClosed | AcpError::RejectedRequest | AcpError::ProtocolError
    )
}

pub(super) fn acp_failure(error: &AcpError) -> FailureItem {
    match error {
        AcpError::ModelNotAdvertised { model } | AcpError::ModelRefused { model } => {
            model_not_advertised_failure(model, false)
        }
        AcpError::InitializeTimeout
        | AcpError::SessionNewTimeout
        | AcpError::SessionLoadTimeout
        | AcpError::SessionResumeTimeout => failure(TAG_STARTUP_TIMEOUT, &error.message()),
        other => failure(other.tag(), &error.message()),
    }
}

pub(super) fn is_fatal_connection_error(error: &AcpError) -> bool {
    matches!(
        error,
        AcpError::InitializeTimeout
            | AcpError::SessionNewTimeout
            | AcpError::SessionLoadTimeout
            | AcpError::SessionResumeTimeout
            | AcpError::TransportClosed
            | AcpError::MalformedFrame
            | AcpError::ProtocolVersion2
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAG_MODEL_NOT_ADVERTISED: &str = "model-not-advertised";

    #[test]
    fn new_worker_allows_five_tries_and_live_worker_allows_one() {
        assert_eq!(max_start_tries(false), 5);
        assert_eq!(max_start_tries(true), 1);
    }

    #[test]
    fn retry_stops_at_max_tries_or_when_not_retryable() {
        assert!(should_retry_start(true, 1, 5));
        assert!(should_retry_start(true, 4, 5));
        assert!(!should_retry_start(true, 5, 5));
        assert!(!should_retry_start(true, 1, 1));
        assert!(!should_retry_start(false, 1, 5));
    }

    #[test]
    fn model_not_advertised_fails_without_retry() {
        let outcome = start_result_outcome(Err(AcpError::ModelNotAdvertised {
            model: "missing".to_string(),
        }));
        assert!(matches!(
            outcome,
            DriverStartOutcome::Failed { error, retryable: false }
                if error.tag == TAG_MODEL_NOT_ADVERTISED
        ));
    }

    #[test]
    fn model_refused_uses_model_tag_and_retries() {
        let outcome = start_result_outcome(Err(AcpError::ModelRefused {
            model: "bad".to_string(),
        }));
        assert!(matches!(
            outcome,
            DriverStartOutcome::Failed { error, retryable: true }
                if error.tag == TAG_MODEL_NOT_ADVERTISED
        ));
    }

    #[test]
    fn retryable_and_non_retryable_errors_match_rules() {
        for err in [
            AcpError::TransportClosed,
            AcpError::RejectedRequest,
            AcpError::ProtocolError,
        ] {
            assert!(matches!(
                start_result_outcome(Err(err)),
                DriverStartOutcome::Failed {
                    retryable: true,
                    ..
                }
            ));
        }
        for err in [
            AcpError::InitializeTimeout,
            AcpError::MalformedFrame,
            AcpError::SignInRequired {
                methods: vec!["oauth".to_string()],
            },
        ] {
            assert!(matches!(
                start_result_outcome(Err(err)),
                DriverStartOutcome::Failed {
                    retryable: false,
                    ..
                }
            ));
        }
    }

    #[test]
    fn acp_failure_maps_model_errors_to_same_tag() {
        let not_advertised = acp_failure(&AcpError::ModelNotAdvertised {
            model: "a".to_string(),
        });
        let refused = acp_failure(&AcpError::ModelRefused {
            model: "b".to_string(),
        });
        assert_eq!(not_advertised.tag, TAG_MODEL_NOT_ADVERTISED);
        assert_eq!(refused.tag, TAG_MODEL_NOT_ADVERTISED);
    }
}
