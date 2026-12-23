use crate::local_agent_settings::LOCAL_PROVIDER_ID;
use crate::model_list::{
    AgentModels, MULTI_MODEL_MIN_ENTRIES, build_model_list, default_model_entry,
    models_after_failed_check, models_after_sign_in_failure,
};
use crate::text::trim_white_space;
use crate::{CoreError, DecisionState, SettingsFileRejected};
use raktar_messages::{
    Event, FromValue, MessageError, ProviderRecord, ProviderRecordChanged, ProviderStatus,
    ReadModelChange, SignInStatus, ToValue, from_text, to_text,
};

/// Spec 15 B172 and the setting event rule: one saved provider record event.
pub const PROVIDER_RECORD_SAVED_EVENT: &str = "setting.provider_record_saved";
pub const PROVIDER_RECORD_KIND: &str = "provider_record";

pub const PROVIDER_DISABLED_MESSAGE: &str = "The provider is disabled.";
pub const PROVIDER_NOT_CONFIGURED_MESSAGE: &str = "Set a local executable for this provider.";
pub const PROVIDER_NOT_FOUND_MESSAGE: &str = "The executable is not available on the PATH.";
pub const PROVIDER_CHECK_FAILED_MESSAGE: &str = "The agent could not create a test session.";
pub const PROVIDER_TIMEOUT_MESSAGE: &str =
    "The test session timed out. The server will retry the check.";
pub const PROVIDER_SIGN_IN_REQUIRED_MESSAGE: &str = "Sign-in is required.";
const PROVIDER_SIGN_IN_METHOD_PREFIX: &str = "Sign-in is required with ";
pub const LOCAL_AGENT_PERMISSION_MODES: [&str; 3] = [
    crate::PERMISSION_MODE_ASK_FIRST,
    crate::PERMISSION_MODE_ACCEPT_EDITS,
    crate::PERMISSION_MODE_UNRESTRICTED,
];

/// Cache lifetime for a successful check with more than one model. Fifteen minutes.
pub const CHECK_CACHE_MANY_MODELS_MS: i64 = 900_000;
/// First cache lifetime for a successful check with zero or one model. Thirty seconds.
pub const CHECK_CACHE_FEW_MODELS_BASE_MS: i64 = 30_000;
/// Upper bound for the doubling cache lifetime of a zero or one model result. Five minutes.
pub const CHECK_CACHE_FEW_MODELS_MAX_MS: i64 = 300_000;
/// Cache lifetime when a result is not reusable.
pub const NO_CHECK_CACHE_MS: i64 = 0;
const CHECK_CACHE_GROWTH_FACTOR: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderCheckResult {
    Checking,
    Disabled,
    NotConfigured,
    NotFound,
    DetectionError {
        message: String,
    },
    CheckSuccess {
        agent_version: Option<String>,
        models: Option<AgentModels>,
    },
    SignInRequired {
        methods: Vec<String>,
    },
    CheckFailed,
    Timeout,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordProviderCheck {
    pub command_id: String,
    pub event_id: String,
    pub stream: String,
    pub occurred_at: String,
    pub provider_id: String,
    pub checked_at: String,
    pub result: ProviderCheckResult,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDecision {
    pub record: ProviderRecord,
    pub event: Event,
    pub read_model_change: ReadModelChange,
}

pub fn record_provider_check(
    state: &DecisionState,
    input: &RecordProviderCheck,
) -> Result<ProviderDecision, CoreError> {
    let earlier = state.provider_record(&input.provider_id);
    let record = build_provider_record(input, earlier);
    let stream_position = state
        .environment_stream_position()
        .checked_add(1)
        .ok_or(CoreError::StreamPositionOverflow)?;
    let payload = ProviderRecordChanged {
        provider_id: input.provider_id.clone(),
        record: record.clone(),
    };
    let event = Event {
        event_sequence: 0,
        event_id: input.event_id.clone(),
        command_id: Some(input.command_id.clone()),
        stream: input.stream.clone(),
        stream_position,
        event_type: PROVIDER_RECORD_SAVED_EVENT.to_string(),
        occurred_at: input.occurred_at.clone(),
        run_id: None,
        turn_step_id: None,
        payload: payload.to_value(),
    };
    let record_text =
        to_text(&record).map_err(|error| CoreError::Message(MessageError::Write(error)))?;
    let read_model_change = ReadModelChange::Put {
        kind: PROVIDER_RECORD_KIND.to_string(),
        key: input.provider_id.clone(),
        record_text,
        thread_id: None,
        place: None,
    };
    Ok(ProviderDecision {
        record,
        event,
        read_model_change,
    })
}

pub(crate) fn apply_provider_record_changed(
    state: DecisionState,
    event: &Event,
) -> Result<DecisionState, CoreError> {
    // Spec 06 E8 and the Settings file term of spec 15: a saved provider record is not a
    // setting of the settings file, so an unreadable record does not reject that file.
    let Ok(changed) = ProviderRecordChanged::from_value(event.payload.clone()) else {
        return Ok(state.with_stream_position(event.stream_position));
    };
    if !crate::local_agent_settings::is_valid_provider_id(&changed.provider_id)
        || validate_provider_record(&changed.record).is_err()
    {
        return Ok(state.with_stream_position(event.stream_position));
    }
    Ok(state.replace_provider_record(changed.provider_id, changed.record, event.stream_position))
}

/// Spec 15 B160, B166 and B167: decode one stored provider record row.
pub fn decode_stored_provider_record(
    record_text: &str,
) -> Result<ProviderRecord, SettingsFileRejected> {
    let record: ProviderRecord = from_text(record_text).map_err(|_| SettingsFileRejected)?;
    validate_provider_record(&record).map_err(|_| SettingsFileRejected)?;
    Ok(record)
}

fn validate_provider_record(record: &ProviderRecord) -> Result<(), SettingsFileRejected> {
    if !is_nonblank_text(&record.checked_at) {
        return Err(SettingsFileRejected);
    }
    if record
        .version
        .as_deref()
        .is_some_and(|text| !is_nonblank_text(text))
    {
        return Err(SettingsFileRejected);
    }
    if record
        .message
        .as_deref()
        .is_some_and(|text| !is_nonblank_text(text))
    {
        return Err(SettingsFileRejected);
    }
    if record.models.is_empty() {
        return Err(SettingsFileRejected);
    }
    for entry in &record.models {
        if !is_nonblank_text(&entry.id) || !is_nonblank_text(&entry.name) {
            return Err(SettingsFileRejected);
        }
    }
    Ok(())
}

fn is_nonblank_text(text: &str) -> bool {
    !trim_white_space(text).is_empty()
}

pub fn check_cache_lifetime_ms(result: &ProviderCheckResult, earlier_lifetime_ms: i64) -> i64 {
    let ProviderCheckResult::CheckSuccess { models, .. } = result else {
        return NO_CHECK_CACHE_MS;
    };
    if build_model_list(models.as_ref(), None).len() >= MULTI_MODEL_MIN_ENTRIES {
        return CHECK_CACHE_MANY_MODELS_MS;
    }
    short_cache_lifetime_ms(earlier_lifetime_ms)
}

fn short_cache_lifetime_ms(earlier_lifetime_ms: i64) -> i64 {
    // A long cache from many models restarts the short sequence at its base.
    if earlier_lifetime_ms <= NO_CHECK_CACHE_MS
        || earlier_lifetime_ms > CHECK_CACHE_FEW_MODELS_MAX_MS
    {
        return CHECK_CACHE_FEW_MODELS_BASE_MS;
    }
    let doubled = earlier_lifetime_ms.saturating_mul(CHECK_CACHE_GROWTH_FACTOR);
    if doubled < CHECK_CACHE_FEW_MODELS_MAX_MS {
        doubled
    } else {
        CHECK_CACHE_FEW_MODELS_MAX_MS
    }
}

fn build_provider_record(
    input: &RecordProviderCheck,
    earlier: Option<&ProviderRecord>,
) -> ProviderRecord {
    match &input.result {
        ProviderCheckResult::Checking => checking_record(input, earlier),
        ProviderCheckResult::Disabled => detection_record(
            input,
            earlier,
            ProviderStatus::Disabled,
            PROVIDER_DISABLED_MESSAGE,
        ),
        ProviderCheckResult::NotConfigured => detection_record(
            input,
            earlier,
            ProviderStatus::Warning,
            PROVIDER_NOT_CONFIGURED_MESSAGE,
        ),
        ProviderCheckResult::NotFound => detection_record(
            input,
            earlier,
            ProviderStatus::Error,
            PROVIDER_NOT_FOUND_MESSAGE,
        ),
        ProviderCheckResult::DetectionError { message } => {
            detection_record(input, earlier, ProviderStatus::Error, message)
        }
        ProviderCheckResult::CheckSuccess {
            agent_version,
            models,
        } => check_success_record(input, earlier, agent_version.as_deref(), models.as_ref()),
        ProviderCheckResult::SignInRequired { methods } => sign_in_record(input, earlier, methods),
        ProviderCheckResult::CheckFailed => {
            failed_check_record(input, earlier, PROVIDER_CHECK_FAILED_MESSAGE)
        }
        ProviderCheckResult::Timeout => {
            failed_check_record(input, earlier, PROVIDER_TIMEOUT_MESSAGE)
        }
    }
}

fn checking_record(
    input: &RecordProviderCheck,
    earlier: Option<&ProviderRecord>,
) -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Warning,
        found: false,
        version: earlier_version(earlier),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: input.checked_at.clone(),
        models: vec![default_model_entry()],
        permission_modes: local_agent_permission_modes(&input.provider_id),
    }
}

fn earlier_version(earlier: Option<&ProviderRecord>) -> Option<String> {
    earlier.and_then(|record| record.version.clone())
}

fn detection_record(
    input: &RecordProviderCheck,
    earlier: Option<&ProviderRecord>,
    status: ProviderStatus,
    message: &str,
) -> ProviderRecord {
    ProviderRecord {
        status,
        found: false,
        version: earlier_version(earlier),
        sign_in_status: SignInStatus::Unknown,
        message: Some(message.to_string()),
        checked_at: input.checked_at.clone(),
        models: vec![default_model_entry()],
        permission_modes: local_agent_permission_modes(&input.provider_id),
    }
}

fn check_success_record(
    input: &RecordProviderCheck,
    earlier: Option<&ProviderRecord>,
    agent_version: Option<&str>,
    models: Option<&AgentModels>,
) -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Ready,
        found: true,
        version: agent_version
            .map(str::to_string)
            .or_else(|| earlier_version(earlier)),
        sign_in_status: SignInStatus::Unknown,
        message: None,
        checked_at: input.checked_at.clone(),
        models: build_model_list(models, earlier),
        permission_modes: local_agent_permission_modes(&input.provider_id),
    }
}

fn sign_in_record(
    input: &RecordProviderCheck,
    earlier: Option<&ProviderRecord>,
    methods: &[String],
) -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Warning,
        found: true,
        version: earlier_version(earlier),
        sign_in_status: SignInStatus::Unauthenticated,
        message: Some(sign_in_message(methods)),
        checked_at: input.checked_at.clone(),
        models: models_after_sign_in_failure(earlier),
        permission_modes: local_agent_permission_modes(&input.provider_id),
    }
}

fn failed_check_record(
    input: &RecordProviderCheck,
    earlier: Option<&ProviderRecord>,
    message: &str,
) -> ProviderRecord {
    ProviderRecord {
        status: ProviderStatus::Warning,
        found: true,
        version: earlier_version(earlier),
        sign_in_status: SignInStatus::Unknown,
        message: Some(message.to_string()),
        checked_at: input.checked_at.clone(),
        models: models_after_failed_check(earlier),
        permission_modes: local_agent_permission_modes(&input.provider_id),
    }
}

fn local_agent_permission_modes(provider_id: &str) -> Vec<String> {
    if provider_id != LOCAL_PROVIDER_ID {
        return Vec::new();
    }
    LOCAL_AGENT_PERMISSION_MODES
        .iter()
        .map(|mode| (*mode).to_string())
        .collect()
}

fn sign_in_message(methods: &[String]) -> String {
    match methods.iter().find(|method| !method.trim().is_empty()) {
        Some(method) => format!("{PROVIDER_SIGN_IN_METHOD_PREFIX}{method}."),
        None => PROVIDER_SIGN_IN_REQUIRED_MESSAGE.to_string(),
    }
}
