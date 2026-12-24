//! Provider, model, permission mode and work style of a draft first send.
//! Spec 10 B7, B8, B13, B28, B51, B84 and B85.

use raktar_client::{PermissionMode, WorkStyle};

use crate::environment_data::EnvironmentViewData;
#[cfg(test)]
use crate::environment_parts::LocalAgentSettings;
use crate::local_state::Draft;
use crate::model_choice::{ProviderData, StoredModelChoice, resolve_model_choice};
use crate::permission_mode_view::{effective_mode, stored_mode};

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

/// Choose the provider, model, permission mode and work style of a first send.
pub fn draft_send_choice(
    draft: &Draft,
    environment: &EnvironmentViewData,
) -> Result<DraftSendChoice, DraftSendBlocker> {
    let providers = ProviderData::from_environment(environment);
    let selection = resolve_model_choice(
        providers.view(),
        &StoredModelChoice::from_draft(draft),
        false,
    )
    .ok_or(DraftSendBlocker::NoProvider)?;
    let modes = providers
        .view()
        .records
        .iter()
        .find(|record| record.provider_id == selection.provider_id)
        .map(|record| record.permission_modes.as_slice())
        .unwrap_or(&[]);
    let permission_mode = effective_mode(stored_mode(draft.permission_mode.as_deref()), modes);
    Ok(DraftSendChoice {
        provider_id: selection.provider_id,
        model: selection.model_id,
        permission_mode,
        work_style: WorkStyle::NormalWork,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::environment_parts::EnvironmentParts;
    use serde_json::{Value, json};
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
        json!({
            "provider_id": id,
            "status": status,
            "found": true,
            "sign_in_status": "unknown",
            "checked_at": "t",
            "models": models
        })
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
        environment_with(records, Vec::new())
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
        ] {
            let choice = draft_send_choice(&draft(None, None, Some(stored)), &env).expect("choice");
            assert_eq!(choice.permission_mode, expected);
        }
    }

    #[test]
    fn p1_unknown_saved_permission_mode_is_ask_first() {
        for stored in ["unknown", "future_mode"] {
            let env = environment(vec![record("local", "ready", &[("m1", true)])]);
            let choice = draft_send_choice(&draft(None, None, Some(stored)), &env).expect("choice");
            assert_eq!(choice.permission_mode, PermissionMode::AskFirst);
        }
    }

    #[test]
    fn owner_draft_with_unsupported_mode_sends_ask_first() {
        let mut rec = record("local", "ready", &[("m1", true)]);
        rec["permission_modes"] = json!(["ask_first", "accept_edits", "unrestricted"]);
        let env = environment(vec![rec]);
        let choice = draft_send_choice(
            &draft(Some("local"), Some("m1"), Some("routine_actions")),
            &env,
        )
        .expect("choice");
        assert_eq!(choice.permission_mode, PermissionMode::AskFirst);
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
        for status in ["ready", "warning"] {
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

    #[test]
    fn p2_missing_draft_provider_takes_enabled_provider_and_b7_model() {
        let env = environment_with(
            vec![
                record("off", "ready", &[("x", true)]),
                record("local", "ready", &[("m1", false), ("m2", true)]),
            ],
            vec![setting("off", false), setting("local", true)],
        );
        let choice =
            draft_send_choice(&draft(Some("gone"), Some("old-model"), None), &env).expect("choice");
        assert_eq!(choice.provider_id, "local");
        assert_eq!(choice.model, "m2");
        let not_loaded = EnvironmentViewData::NotReadYet;
        let choice = draft_send_choice(&draft(Some("gone"), Some("old-model"), None), &not_loaded)
            .expect("old pair before data");
        assert_eq!(choice.provider_id, "gone");
        assert_eq!(choice.model, "old-model");
    }

    #[test]
    fn p2_default_model_entry_takes_b7_model_and_is_no_error_choice() {
        let env = environment(vec![record("local", "ready", &[("m1", true)])]);
        let choice =
            draft_send_choice(&draft(Some("local"), Some("default"), None), &env).expect("choice");
        assert_eq!(choice.model, "m1");
        let no_default = environment(vec![record(
            "local",
            "ready",
            &[("first", false), ("second", false)],
        )]);
        let choice = draft_send_choice(&draft(Some("local"), Some("default"), None), &no_default)
            .expect("choice");
        assert_eq!(choice.model, "first");
        let error = environment(vec![record("local", "error", &[("m1", true)])]);
        assert_eq!(
            draft_send_choice(&draft(Some("local"), Some("default"), None), &error),
            Err(DraftSendBlocker::NoProvider)
        );
        assert_eq!(
            draft_send_choice(&draft(Some("local"), None, None), &error),
            Err(DraftSendBlocker::NoProvider)
        );
        let kept = draft_send_choice(&draft(Some("local"), Some("gone"), None), &error)
            .expect("chosen model stays for the error rule");
        assert_eq!(kept.model, "gone");
    }
}
