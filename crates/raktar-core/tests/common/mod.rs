#![allow(dead_code)]

use raktar_core::{
    AgentModel, AgentModelOptions, AgentModels, DEFAULT_MODEL_ID, DecisionState,
    ProviderCheckResult, ProviderDecision, RecordProviderCheck, apply, record_provider_check,
};
use raktar_messages::ModelEntry;

pub const PROVIDER_ID: &str = "local-acp";
pub const OTHER_PROVIDER_ID: &str = "second-acp";
pub const STREAM: &str = "environment:env-1";
pub const TIME_1: &str = "2026-12-21T16:00:00Z";
pub const TIME_2: &str = "2026-12-21T16:05:00Z";

pub fn model(id: &str, name: &str) -> AgentModel {
    AgentModel {
        id: id.to_string(),
        name: name.to_string(),
    }
}

pub fn entry(id: &str, name: &str, default_flag: bool) -> ModelEntry {
    ModelEntry {
        id: id.to_string(),
        name: name.to_string(),
        default_flag,
    }
}

pub fn list(models: Vec<AgentModel>, current: Option<&str>) -> AgentModels {
    AgentModels::ModelList {
        current_model: current.map(str::to_string),
        models,
    }
}

pub fn choice(options: AgentModelOptions, current: Option<&str>) -> AgentModels {
    AgentModels::ModelChoice {
        current_value: current.map(str::to_string),
        options,
    }
}

pub fn success(version: &str, models: Option<AgentModels>) -> ProviderCheckResult {
    success_with_optional_version(Some(version), models)
}

pub fn success_with_optional_version(
    version: Option<&str>,
    models: Option<AgentModels>,
) -> ProviderCheckResult {
    ProviderCheckResult::CheckSuccess {
        agent_version: version.map(str::to_string),
        models,
    }
}

pub fn input(
    provider_id: &str,
    result: ProviderCheckResult,
    checked_at: &str,
    seq: u32,
) -> RecordProviderCheck {
    let label = seq.to_string();
    RecordProviderCheck {
        command_id: format!("cmd-{label}"),
        event_id: format!("evt-{label}"),
        stream: STREAM.to_string(),
        occurred_at: checked_at.to_string(),
        provider_id: provider_id.to_string(),
        checked_at: checked_at.to_string(),
        result,
    }
}

pub fn run(
    state: DecisionState,
    result: ProviderCheckResult,
    checked_at: &str,
    seq: u32,
) -> (DecisionState, ProviderDecision) {
    let command = input(PROVIDER_ID, result, checked_at, seq);
    let decision = record_provider_check(&state, &command).expect("record provider check");
    let next = apply(state, &decision.event).expect("apply provider event");
    (next, decision)
}

pub fn assert_default_only(models: &[ModelEntry]) {
    assert_eq!(models.len(), 1);
    let entry = models.first().expect("default entry");
    assert_eq!(entry.id, DEFAULT_MODEL_ID);
    assert_eq!(entry.name, DEFAULT_MODEL_ID);
    assert!(entry.default_flag);
}
