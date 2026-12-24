//! Provider, model, permission mode and work style of a draft first send.
//! Spec 10 B7, B8, B13, B28 and B84.

use raktar_client::{PermissionMode, WorkStyle};
use serde_json::Value;

use crate::environment_data::EnvironmentViewData;
use crate::environment_parts::LocalAgentSettings;
use crate::local_state::Draft;

const PROVIDER_ID_FIELD: &str = "provider_id";
const STATUS_FIELD: &str = "status";
const MODELS_FIELD: &str = "models";
const MODEL_ID_FIELD: &str = "id";
const DEFAULT_FLAG_FIELD: &str = "default_flag";
const PROVIDER_DISABLED: &str = "disabled";
const PROVIDER_ERROR: &str = "error";
const PERMISSION_ASK_FIRST: &str = "ask_first";
const PERMISSION_ACCEPT_EDITS: &str = "accept_edits";
const PERMISSION_ROUTINE_ACTIONS: &str = "routine_actions";

/// The first send fields chosen from the draft and the live data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSendChoice {
    pub provider_id: String,
    pub model: String,
    pub permission_mode: PermissionMode,
    pub work_style: WorkStyle,
}

/// What holds the first send back. Spec 10 B10 and E4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftSendBlocker {
    NoProvider,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProviderEntry {
    provider_id: String,
    status: String,
    models: Vec<ModelEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ModelEntry {
    id: String,
    default_flag: Option<bool>,
}

/// Choose the provider, model, permission mode and work style of a first send.
pub fn draft_send_choice(
    draft: &Draft,
    environment: &EnvironmentViewData,
) -> Result<DraftSendChoice, DraftSendBlocker> {
    let (provider_id, model) =
        choose_provider_and_model(draft, environment).ok_or(DraftSendBlocker::NoProvider)?;
    Ok(DraftSendChoice {
        provider_id,
        model,
        permission_mode: chosen_permission_mode(draft),
        work_style: WorkStyle::NormalWork,
    })
}

/// Permission mode of the draft, else Unrestricted. Spec 10 B13.
pub fn chosen_permission_mode(draft: &Draft) -> PermissionMode {
    match draft.permission_mode.as_deref() {
        Some(PERMISSION_ASK_FIRST) => PermissionMode::AskFirst,
        Some(PERMISSION_ACCEPT_EDITS) => PermissionMode::AcceptEdits,
        Some(PERMISSION_ROUTINE_ACTIONS) => PermissionMode::RoutineActions,
        _ => PermissionMode::Unrestricted,
    }
}

fn choose_provider_and_model(
    draft: &Draft,
    environment: &EnvironmentViewData,
) -> Option<(String, String)> {
    let Some(parts) = environment.parts() else {
        return draft_choice_without_environment(draft);
    };
    let records = parse_provider_records(&parts.provider_records);
    let enabled_ids = enabled_provider_ids(&parts.local_agent_settings, &records);
    let has_model_choice = draft.model.is_some();

    if let Some(provider_id) = draft.configured_provider.as_deref()
        && let Some(record) = records
            .iter()
            .find(|entry| entry.provider_id == provider_id)
    {
        if !record_selectable(record, &enabled_ids, has_model_choice) {
            return None;
        }
        let model = draft
            .model
            .clone()
            .or_else(|| default_model(&record.models))?;
        return Some((record.provider_id.clone(), model));
    }
    if let (Some(provider_id), Some(model)) =
        (draft.configured_provider.as_deref(), draft.model.clone())
    {
        return Some((provider_id.to_string(), model));
    }

    let record = records
        .iter()
        .find(|entry| record_selectable(entry, &enabled_ids, has_model_choice))?;
    let model = draft
        .model
        .clone()
        .or_else(|| default_model(&record.models))?;
    Some((record.provider_id.clone(), model))
}

fn draft_choice_without_environment(draft: &Draft) -> Option<(String, String)> {
    match (draft.configured_provider.as_deref(), draft.model.clone()) {
        (Some(provider_id), Some(model)) => Some((provider_id.to_string(), model)),
        _ => None,
    }
}

fn parse_provider_records(value: &Value) -> Vec<ProviderEntry> {
    let Some(records) = value.as_array() else {
        return Vec::new();
    };
    records.iter().filter_map(parse_provider_record).collect()
}

fn parse_provider_record(record: &Value) -> Option<ProviderEntry> {
    let provider_id = record.get(PROVIDER_ID_FIELD)?.as_str()?.to_string();
    let status = record
        .get(STATUS_FIELD)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let models = record
        .get(MODELS_FIELD)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(parse_model).collect())
        .unwrap_or_default();
    Some(ProviderEntry {
        provider_id,
        status,
        models,
    })
}

fn parse_model(model: &Value) -> Option<ModelEntry> {
    let id = model.get(MODEL_ID_FIELD)?.as_str()?.to_string();
    let default_flag = model.get(DEFAULT_FLAG_FIELD).and_then(Value::as_bool);
    Some(ModelEntry { id, default_flag })
}

fn enabled_provider_ids(settings: &[LocalAgentSettings], records: &[ProviderEntry]) -> Vec<String> {
    if settings.is_empty() {
        return records
            .iter()
            .filter(|record| record.status != PROVIDER_DISABLED)
            .map(|record| record.provider_id.clone())
            .collect();
    }
    settings
        .iter()
        .filter(|setting| setting.enabled)
        .map(|setting| setting.provider_id.clone())
        .collect()
}

fn record_selectable(
    record: &ProviderEntry,
    enabled_ids: &[String],
    draft_has_model_choice: bool,
) -> bool {
    if !enabled_ids
        .iter()
        .any(|provider_id| provider_id == &record.provider_id)
    {
        return false;
    }
    match record.status.as_str() {
        PROVIDER_DISABLED => false,
        PROVIDER_ERROR => draft_has_model_choice,
        _ => true,
    }
}

fn default_model(models: &[ModelEntry]) -> Option<String> {
    models
        .iter()
        .find(|model| model.default_flag == Some(true))
        .or_else(|| models.first())
        .map(|model| model.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment_parts::EnvironmentParts;
    use serde_json::json;
    use std::sync::Arc;

    fn draft(provider: Option<&str>, model: Option<&str>, mode: Option<&str>) -> Draft {
        Draft {
            draft_id: "d1".to_string(),
            environment_id: "env-1".to_string(),
            project_id: "p1".to_string(),
            created_at_ms: 1,
            text: "hello".to_string(),
            configured_provider: provider.map(str::to_string),
            model: model.map(str::to_string),
            permission_mode: mode.map(str::to_string),
            promotion_target: None,
            first_message_id: None,
            promotion_started_this_run: false,
        }
    }

    fn record(id: &str, status: &str, models: &[(&str, bool)]) -> Value {
        let models: Vec<Value> = models
            .iter()
            .map(|(model_id, default)| {
                json!({"id": model_id, "name": model_id, "default_flag": default})
            })
            .collect();
        json!({"provider_id": id, "status": status, "models": models})
    }

    fn setting(id: &str, enabled: bool) -> LocalAgentSettings {
        LocalAgentSettings {
            provider_id: id.to_string(),
            enabled,
            display_name: None,
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: Vec::new(),
        }
    }

    fn environment_with(
        records: Vec<Value>,
        settings: Vec<LocalAgentSettings>,
    ) -> EnvironmentViewData {
        let parts = EnvironmentParts {
            environment_profile: Arc::new(json!({})),
            server_settings: Arc::new(json!({})),
            keyboard_bindings: Arc::new(Default::default()),
            provider_records: Arc::new(Value::Array(records)),
            local_agent_settings: Arc::new(settings),
            startup_report: Arc::new(None),
        };
        EnvironmentViewData::Live(Arc::new(parts))
    }

    fn environment(records: Vec<Value>) -> EnvironmentViewData {
        environment_with(records, vec![setting("local", true)])
    }

    #[test]
    fn b7_e10_first_enabled_provider_default_model_else_first() {
        let records = vec![
            record("off", "ready", &[("first", true), ("later", false)]),
            record(
                "local",
                "ready",
                &[("m1", false), ("m2", true), ("m3", false)],
            ),
            record("other", "ready", &[("o1", true)]),
        ];
        let env = environment_with(records, vec![setting("off", false), setting("local", true)]);
        let choice = draft_send_choice(&draft(None, None, None), &env).expect("choice");
        assert_eq!(choice.provider_id, "local");
        assert_eq!(choice.model, "m2");

        let no_default = environment(vec![record(
            "local",
            "ready",
            &[("first", false), ("second", false)],
        )]);
        let choice = draft_send_choice(&draft(None, None, None), &no_default).expect("choice");
        assert_eq!(choice.model, "first");
    }

    #[test]
    fn b8_a2_draft_choices_win_for_provider_and_model() {
        let records = vec![
            record("first", "ready", &[("f1", true)]),
            record("chosen", "ready", &[("c1", true), ("c2", false)]),
        ];
        let env = environment(records);
        let choice =
            draft_send_choice(&draft(Some("chosen"), Some("c2"), None), &env).expect("choice");
        assert_eq!(choice.provider_id, "chosen");
        assert_eq!(choice.model, "c2");

        let provider_only =
            draft_send_choice(&draft(Some("chosen"), None, None), &env).expect("choice");
        assert_eq!(provider_only.provider_id, "chosen");
        assert_eq!(provider_only.model, "c1");

        let model_only = draft_send_choice(&draft(None, Some("f9"), None), &env).expect("choice");
        assert_eq!(model_only.provider_id, "first");
        assert_eq!(model_only.model, "f9");
    }

    #[test]
    fn b13_b28_permission_mode_defaults_to_unrestricted_and_work_style_is_normal() {
        let env = environment(vec![record("local", "ready", &[("m1", true)])]);
        let default = draft_send_choice(&draft(None, None, None), &env).expect("choice");
        assert_eq!(default.permission_mode, PermissionMode::Unrestricted);
        assert_eq!(default.work_style, WorkStyle::NormalWork);
        for (stored, expected) in [
            ("ask_first", PermissionMode::AskFirst),
            ("accept_edits", PermissionMode::AcceptEdits),
            ("routine_actions", PermissionMode::RoutineActions),
            ("unrestricted", PermissionMode::Unrestricted),
            ("unknown", PermissionMode::Unrestricted),
        ] {
            let choice = draft_send_choice(&draft(None, None, Some(stored)), &env).expect("choice");
            assert_eq!(choice.permission_mode, expected);
        }
    }

    #[test]
    fn b10_e4_no_enabled_provider_is_a_blocker() {
        let disabled = environment(vec![record("local", "disabled", &[("m1", true)])]);
        assert_eq!(
            draft_send_choice(&draft(None, None, None), &disabled),
            Err(DraftSendBlocker::NoProvider)
        );
        let off = environment_with(
            vec![record("local", "ready", &[("m1", true)])],
            vec![setting("local", false)],
        );
        assert_eq!(
            draft_send_choice(&draft(None, None, None), &off),
            Err(DraftSendBlocker::NoProvider)
        );
        let empty = environment(Vec::new());
        assert_eq!(
            draft_send_choice(&draft(None, None, None), &empty),
            Err(DraftSendBlocker::NoProvider)
        );
    }

    #[test]
    fn b84_a22_agent_in_error_needs_a_draft_model_choice() {
        let failing = environment(vec![record("local", "error", &[("m1", true)])]);
        assert_eq!(
            draft_send_choice(&draft(None, None, None), &failing),
            Err(DraftSendBlocker::NoProvider)
        );
        let chosen = draft_send_choice(&draft(None, Some("m1"), None), &failing).expect("choice");
        assert_eq!(chosen.provider_id, "local");
        assert_eq!(chosen.model, "m1");
    }

    #[test]
    fn b10_b84_ready_and_warning_agents_need_no_model_choice() {
        for status in ["ready", "warning", "checking"] {
            let env = environment(vec![record("local", status, &[("m1", true)])]);
            let choice = draft_send_choice(&draft(None, None, None), &env).expect("choice");
            assert_eq!(choice.provider_id, "local");
            assert_eq!(choice.model, "m1");
        }
    }

    #[test]
    fn b7_provider_with_no_models_cannot_choose_a_model() {
        let env = environment(vec![record("local", "ready", &[])]);
        assert_eq!(
            draft_send_choice(&draft(None, None, None), &env),
            Err(DraftSendBlocker::NoProvider)
        );
    }

    #[test]
    fn b8_b85_chosen_model_is_used_when_the_provider_record_lacks_it() {
        let env = environment(vec![record("local", "ready", &[("m1", true)])]);
        let choice =
            draft_send_choice(&draft(Some("local"), Some("gone"), None), &env).expect("choice");
        assert_eq!(choice.provider_id, "local");
        assert_eq!(choice.model, "gone");
    }
}
