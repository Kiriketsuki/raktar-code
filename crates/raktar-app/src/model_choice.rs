//! One pure rule for the provider and model of a draft, a thread and a new draft.
//! Spec 10 B6, B7, B8, B51, B84, B85, B88, E10 and E11. Spec 06 B39.

use raktar_client::{ProviderModel, ProviderRecord, ProviderStatus};
use serde::{Deserialize, Serialize};

use crate::environment_data::EnvironmentViewData;
use crate::environment_parts::{LocalAgentSettings, parse_provider_records};
use crate::local_state::Draft;

pub const DEFAULT_MODEL_ID: &str = "default";

/// The last agent and model choice of the whole device. Spec 10 B88 and 14 B26.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastModelChoice {
    pub provider_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Choice fields as a draft or a thread keeps them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoredModelChoice {
    pub provider_id: Option<String>,
    pub model: Option<String>,
}

impl StoredModelChoice {
    pub fn from_draft(draft: &Draft) -> Self {
        Self {
            provider_id: draft.configured_provider.clone(),
            model: draft.model.clone(),
        }
    }

    pub fn from_thread(provider_id: &str, model: &str) -> Self {
        Self {
            provider_id: Some(provider_id.to_string()),
            model: Some(model.to_string()),
        }
    }

    pub fn from_last(choice: &LastModelChoice) -> Self {
        Self {
            provider_id: Some(choice.provider_id.clone()),
            model: choice.model.clone(),
        }
    }

    /// The chosen model id when it is a fixed model and not the default model entry.
    pub fn fixed_model(&self) -> Option<&str> {
        fixed_model(self.model.as_deref())
    }
}

/// Provider and model that the chooser shows and that a send uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSelection {
    pub provider_id: String,
    pub model_id: String,
}

/// Provider and model choice that a new draft stores. Spec 10 B88.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewDraftChoice {
    pub provider_id: Option<String>,
    pub model: Option<String>,
}

/// Pure view of the provider records and the agent settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderView<'a> {
    pub loaded: bool,
    pub records: &'a [ProviderRecord],
    pub settings: &'a [LocalAgentSettings],
}

impl<'a> ProviderView<'a> {
    pub fn new(
        loaded: bool,
        records: &'a [ProviderRecord],
        settings: &'a [LocalAgentSettings],
    ) -> Self {
        Self {
            loaded,
            records,
            settings,
        }
    }
}

/// Provider data of one environment, owned for one rule call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderData<'a> {
    loaded: bool,
    records: Vec<ProviderRecord>,
    settings: &'a [LocalAgentSettings],
}

impl<'a> ProviderData<'a> {
    pub fn from_environment(environment: &'a EnvironmentViewData) -> Self {
        match environment.parts() {
            Some(parts) => Self {
                loaded: true,
                records: parse_provider_records(&parts.provider_records),
                settings: parts.local_agent_settings.as_slice(),
            },
            None => Self {
                loaded: false,
                records: Vec::new(),
                settings: &[],
            },
        }
    }

    pub fn view(&self) -> ProviderView<'_> {
        ProviderView::new(self.loaded, &self.records, self.settings)
    }
}

pub fn normalize_model(model: Option<&str>) -> Option<String> {
    match model {
        None => None,
        Some(text) if text.is_empty() || text == DEFAULT_MODEL_ID => None,
        Some(text) => Some(text.to_string()),
    }
}

pub fn fixed_model(model: Option<&str>) -> Option<&str> {
    model.filter(|text| !text.is_empty() && *text != DEFAULT_MODEL_ID)
}

pub fn agent_display_name(
    settings: &[LocalAgentSettings],
    provider_id: Option<&str>,
) -> Option<String> {
    let setting = provider_id
        .and_then(|id| settings.iter().find(|setting| setting.provider_id == id))
        .or_else(|| settings.first());
    setting
        .and_then(|setting| setting.display_name.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}

pub fn default_model_id(models: &[ProviderModel]) -> Option<String> {
    models
        .iter()
        .find(|model| model.default_flag == Some(true))
        .or_else(|| models.first())
        .map(|model| model.id.clone())
}

fn enabled_provider_ids(
    settings: &[LocalAgentSettings],
    records: &[ProviderRecord],
) -> Vec<String> {
    if settings.is_empty() {
        return records
            .iter()
            .filter(|record| record.status != ProviderStatus::Disabled)
            .map(|record| record.provider_id.clone())
            .collect();
    }
    settings
        .iter()
        .filter(|setting| setting.enabled)
        .map(|setting| setting.provider_id.clone())
        .collect()
}

fn record_enabled(record: &ProviderRecord, enabled_ids: &[String]) -> bool {
    enabled_ids
        .iter()
        .any(|provider_id| provider_id == &record.provider_id)
        && record.status != ProviderStatus::Disabled
}

fn record_usable(record: &ProviderRecord, enabled_ids: &[String], allow_error: bool) -> bool {
    if !record_enabled(record, enabled_ids) {
        return false;
    }
    record.status != ProviderStatus::Error || allow_error
}

fn first_usable_record<'a>(
    records: &'a [ProviderRecord],
    enabled_ids: &[String],
    allow_error: bool,
) -> Option<&'a ProviderRecord> {
    records
        .iter()
        .find(|record| record_usable(record, enabled_ids, allow_error))
}

fn selection_for_record(record: &ProviderRecord, model: Option<String>) -> Option<ModelSelection> {
    let model_id = model.or_else(|| default_model_id(&record.models))?;
    Some(ModelSelection {
        provider_id: record.provider_id.clone(),
        model_id,
    })
}

fn resolve_with_parts(
    view: ProviderView<'_>,
    stored: &StoredModelChoice,
    started_thread: bool,
) -> Option<ModelSelection> {
    if started_thread {
        return resolve_thread_with_parts(view.records, stored);
    }
    let enabled_ids = enabled_provider_ids(view.settings, view.records);
    let allow_error = stored.fixed_model().is_some();
    if let Some(provider_id) = stored.provider_id.as_deref() {
        if let Some(record) = view
            .records
            .iter()
            .find(|record| record.provider_id == provider_id)
        {
            if !record_usable(record, &enabled_ids, allow_error) {
                return None;
            }
            return selection_for_record(record, stored.fixed_model().map(str::to_string));
        }
        let record = first_usable_record(view.records, &enabled_ids, false)?;
        return selection_for_record(record, None);
    }
    let record = first_usable_record(view.records, &enabled_ids, allow_error)?;
    selection_for_record(record, stored.fixed_model().map(str::to_string))
}

fn resolve_thread_with_parts(
    records: &[ProviderRecord],
    stored: &StoredModelChoice,
) -> Option<ModelSelection> {
    let provider_id = stored.provider_id.clone()?;
    let fixed = stored.fixed_model().map(str::to_string);
    if let Some(record) = records
        .iter()
        .find(|record| record.provider_id == provider_id)
    {
        return selection_for_record(record, fixed);
    }
    let model_id = fixed.or_else(|| stored.model.clone())?;
    Some(ModelSelection {
        provider_id,
        model_id,
    })
}

/// Resolve the shown provider and model of a draft or thread. Spec 10 B7, B51, B84, B85.
pub fn resolve_model_choice(
    view: ProviderView<'_>,
    stored: &StoredModelChoice,
    started_thread: bool,
) -> Option<ModelSelection> {
    if !view.loaded {
        let provider_id = stored.provider_id.clone()?;
        let model_id = stored.fixed_model()?.to_string();
        return Some(ModelSelection {
            provider_id,
            model_id,
        });
    }
    resolve_with_parts(view, stored, started_thread)
}

/// Provider and model that a new draft takes. Spec 10 B88.
pub fn new_draft_choice(
    view: ProviderView<'_>,
    open_choice: Option<&StoredModelChoice>,
    last_choice: Option<&LastModelChoice>,
) -> NewDraftChoice {
    let source = if let Some(open) = open_choice {
        open.clone()
    } else if let Some(last) = last_choice {
        StoredModelChoice::from_last(last)
    } else {
        StoredModelChoice::default()
    };
    match resolve_model_choice(view, &source, false) {
        Some(selection) => {
            let keeps_model = source_keeps_model(&source, &selection);
            NewDraftChoice {
                provider_id: Some(selection.provider_id),
                model: if keeps_model {
                    normalize_model(Some(&selection.model_id))
                } else {
                    None
                },
            }
        }
        None if !view.loaded => NewDraftChoice {
            provider_id: source.provider_id,
            model: normalize_model(source.model.as_deref()),
        },
        None => NewDraftChoice::default(),
    }
}

fn source_keeps_model(source: &StoredModelChoice, selection: &ModelSelection) -> bool {
    let Some(fixed) = source.fixed_model() else {
        return false;
    };
    if fixed != selection.model_id.as_str() {
        return false;
    }
    source
        .provider_id
        .as_deref()
        .is_none_or(|provider_id| provider_id == selection.provider_id)
}

/// Store a chosen model in a draft. Spec 10 B8 and B15.
pub fn with_draft_model_choice(draft: &Draft, provider_id: &str, model_id: &str) -> Draft {
    let mut next = draft.clone();
    next.configured_provider = Some(provider_id.to_string());
    next.model = normalize_model(Some(model_id));
    next
}

/// The last choice of the device for a chosen model. Spec 10 B88 and 14 B26.
pub fn last_choice_for(provider_id: &str, model_id: &str) -> LastModelChoice {
    LastModelChoice {
        provider_id: provider_id.to_string(),
        model: normalize_model(Some(model_id)),
    }
}

pub fn draft_has_model_choice(draft: &Draft) -> bool {
    fixed_model(draft.model.as_deref()).is_some()
}

/// Provider availability of spec 10 B10, B20 and B84.
pub fn provider_available(
    view: ProviderView<'_>,
    started_thread: bool,
    draft_has_model_choice: bool,
    chosen_provider: Option<&str>,
) -> bool {
    if !view.loaded {
        return true;
    }
    if view.records.is_empty() && view.settings.is_empty() {
        return true;
    }
    if view.records.is_empty() {
        return view.settings.iter().any(|setting| setting.enabled);
    }
    let enabled_ids = enabled_provider_ids(view.settings, view.records);
    if enabled_ids.is_empty() {
        return false;
    }
    let allow_error = started_thread || draft_has_model_choice;
    if let Some(provider_id) = chosen_provider {
        if let Some(record) = view
            .records
            .iter()
            .find(|record| record.provider_id == provider_id)
        {
            return record_usable(record, &enabled_ids, allow_error);
        }
        if started_thread {
            return false;
        }
        return view
            .records
            .iter()
            .any(|record| record_usable(record, &enabled_ids, false));
    }
    view.records
        .iter()
        .any(|record| record_usable(record, &enabled_ids, allow_error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use raktar_client::SignInStatus;

    fn model_item(id: &str, default: bool) -> ProviderModel {
        ProviderModel {
            id: id.to_string(),
            name: id.to_string(),
            default_flag: Some(default),
        }
    }

    fn record(id: &str, status: ProviderStatus, models: Vec<ProviderModel>) -> ProviderRecord {
        ProviderRecord {
            provider_id: id.to_string(),
            status,
            found: true,
            version: None,
            sign_in_status: SignInStatus::Unknown,
            message: None,
            checked_at: "2027-01-01T00:00:00Z".to_string(),
            models,
            permission_modes: Vec::new(),
        }
    }

    fn ready(id: &str, models: &[(&str, bool)]) -> ProviderRecord {
        let items = models
            .iter()
            .map(|(model_id, default)| model_item(model_id, *default))
            .collect();
        record(id, ProviderStatus::Ready, items)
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

    fn view<'a>(
        records: &'a [ProviderRecord],
        settings: &'a [LocalAgentSettings],
    ) -> ProviderView<'a> {
        ProviderView::new(true, records, settings)
    }

    fn draft(provider: Option<&str>, model_id: Option<&str>, mode: Option<&str>) -> Draft {
        Draft {
            draft_id: "d1".to_string(),
            environment_id: "env-1".to_string(),
            project_id: "p1".to_string(),
            created_at_ms: 1,
            text: "hello".to_string(),
            configured_provider: provider.map(str::to_string),
            model: model_id.map(str::to_string),
            permission_mode: mode.map(str::to_string),
            promotion_target: None,
            first_message_id: None,
            promotion_started_this_run: false,
        }
    }

    fn stored(provider: Option<&str>, model_id: Option<&str>) -> StoredModelChoice {
        StoredModelChoice {
            provider_id: provider.map(str::to_string),
            model: model_id.map(str::to_string),
        }
    }

    fn last(provider: &str, model_id: Option<&str>) -> LastModelChoice {
        LastModelChoice {
            provider_id: provider.to_string(),
            model: model_id.map(str::to_string),
        }
    }

    #[test]
    fn b7_e10_e11_default_flag_then_first_model_then_default_entry() {
        let records = vec![ready(
            "local",
            &[("m1", false), ("m2", true), ("m3", false)],
        )];
        let settings = vec![setting("local", true)];
        let choice = resolve_model_choice(view(&records, &settings), &stored(None, None), false)
            .expect("choice");
        assert_eq!(choice.model_id, "m2");
        let no_flag = vec![ready("local", &[("first", false), ("second", false)])];
        let choice = resolve_model_choice(view(&no_flag, &settings), &stored(None, None), false)
            .expect("choice");
        assert_eq!(choice.model_id, "first");
        let default_entry = vec![ready("local", &[("default", true)])];
        let choice =
            resolve_model_choice(view(&default_entry, &settings), &stored(None, None), false)
                .expect("choice");
        assert_eq!(choice.model_id, DEFAULT_MODEL_ID);
    }

    #[test]
    fn b6_provider_order_prefers_enabled_provider_and_default_flag() {
        let records = vec![
            ready("off", &[("first", true)]),
            ready("local", &[("m1", false), ("m2", true)]),
        ];
        let settings = vec![setting("off", false), setting("local", true)];
        let choice = resolve_model_choice(view(&records, &settings), &stored(None, None), false)
            .expect("choice");
        assert_eq!(choice.provider_id, "local");
        assert_eq!(choice.model_id, "m2");
    }

    #[test]
    fn b8_draft_choices_win_and_model_only_keeps_the_model() {
        let records = vec![
            ready("first", &[("f1", true)]),
            ready("chosen", &[("c1", true), ("c2", false)]),
        ];
        let settings = vec![setting("first", true), setting("chosen", true)];
        let change = resolve_model_choice(
            view(&records, &settings),
            &stored(Some("chosen"), Some("c2")),
            false,
        )
        .expect("c");
        assert_eq!(change.provider_id, "chosen");
        assert_eq!(change.model_id, "c2");
        let provider_only = resolve_model_choice(
            view(&records, &settings),
            &stored(Some("chosen"), None),
            false,
        )
        .expect("c");
        assert_eq!(provider_only.model_id, "c1");
        let model_only =
            resolve_model_choice(view(&records, &settings), &stored(None, Some("f9")), false)
                .expect("c");
        assert_eq!(model_only.provider_id, "first");
        assert_eq!(model_only.model_id, "f9");
    }

    #[test]
    fn b51_b85_missing_provider_uses_b7_and_left_model_is_kept() {
        let records = vec![ready("local", &[("m1", true), ("m2", false)])];
        let settings = vec![setting("local", true)];
        let env = view(&records, &settings);
        let missing =
            resolve_model_choice(env, &stored(Some("gone"), Some("x")), false).expect("choice");
        assert_eq!(missing.provider_id, "local");
        assert_eq!(missing.model_id, "m1");
        let left =
            resolve_model_choice(env, &stored(Some("local"), Some("left")), false).expect("c");
        assert_eq!(left.model_id, "left");
        let default_entry =
            resolve_model_choice(env, &stored(Some("local"), Some("default")), false).expect("c");
        assert_eq!(default_entry.model_id, "m1");
    }

    #[test]
    fn b10_b84_availability_and_error_provider_rules() {
        let settings = vec![setting("local", true)];
        for status in [
            ProviderStatus::Ready,
            ProviderStatus::Warning,
            ProviderStatus::Error,
        ] {
            let records = vec![record("local", status, vec![model_item("m1", true)])];
            let env = view(&records, &settings);
            let choice = resolve_model_choice(env, &stored(None, None), false);
            if status == ProviderStatus::Error {
                assert!(choice.is_none());
                assert!(!provider_available(env, false, false, None));
                assert!(provider_available(env, false, true, None));
                assert!(provider_available(env, true, false, None));
            } else {
                assert_eq!(choice.expect("choice").provider_id, "local");
                assert!(provider_available(env, false, false, None));
            }
        }
        let failing = vec![record(
            "local",
            ProviderStatus::Error,
            vec![model_item("m1", true)],
        )];
        let env = view(&failing, &settings);
        let fixed =
            resolve_model_choice(env, &stored(Some("local"), Some("m1")), false).expect("c");
        assert_eq!(fixed.model_id, "m1");
        let thread =
            resolve_model_choice(env, &StoredModelChoice::from_thread("local", "m1"), true)
                .expect("thread");
        assert_eq!(thread.model_id, "m1");
    }

    #[test]
    fn b84_p5_availability_asks_for_the_chosen_agent() {
        let records = vec![
            ready("other", &[("o1", true)]),
            record("local", ProviderStatus::Error, vec![model_item("m1", true)]),
        ];
        let settings = vec![setting("other", true), setting("local", true)];
        let env = view(&records, &settings);
        assert!(provider_available(env, false, false, Some("other")));
        assert!(!provider_available(env, false, false, Some("local")));
        assert!(provider_available(env, false, true, Some("local")));
        assert!(provider_available(env, true, false, Some("local")));
        assert!(provider_available(env, false, false, Some("gone")));
        assert!(!provider_available(env, true, false, Some("gone")));
    }

    #[test]
    fn b84_p5_disabled_chosen_agent_is_not_available_through_another_agent() {
        let records = vec![
            ready("other", &[("o1", true)]),
            record(
                "local",
                ProviderStatus::Disabled,
                vec![model_item("m1", true)],
            ),
        ];
        let settings = vec![setting("other", true), setting("local", true)];
        let env = view(&records, &settings);
        assert!(!provider_available(env, true, false, Some("local")));
        assert!(!provider_available(env, false, true, Some("local")));
        assert!(provider_available(env, true, false, Some("other")));
    }

    #[test]
    fn b10_disabled_and_off_providers_are_not_available() {
        let disabled = vec![record(
            "local",
            ProviderStatus::Disabled,
            vec![model_item("m1", true)],
        )];
        let on = vec![setting("local", true)];
        assert!(resolve_model_choice(view(&disabled, &on), &stored(None, None), false).is_none());
        assert!(!provider_available(
            view(&disabled, &on),
            true,
            true,
            Some("local")
        ));
        let ready = vec![ready("local", &[("m1", true)])];
        let off = vec![setting("local", false)];
        assert!(resolve_model_choice(view(&ready, &off), &stored(None, None), false).is_none());
        assert!(!provider_available(
            view(&ready, &off),
            false,
            false,
            Some("local")
        ));
        let empty: Vec<ProviderRecord> = Vec::new();
        let env = view(&empty, &on);
        assert!(resolve_model_choice(env, &stored(None, None), false).is_none());
    }

    #[test]
    fn b88_table_of_new_draft_choices() {
        let records = vec![ready("local", &[("m1", true), ("m2", false)])];
        let settings = vec![setting("local", true)];
        let env = view(&records, &settings);
        let saved_last = last("local", Some("m2"));
        let open = stored(Some("local"), Some("m1"));
        assert_eq!(
            new_draft_choice(env, Some(&open), Some(&saved_last)),
            NewDraftChoice {
                provider_id: Some("local".to_string()),
                model: Some("m1".to_string()),
            }
        );
        assert_eq!(
            new_draft_choice(env, None, Some(&saved_last)),
            NewDraftChoice {
                provider_id: Some("local".to_string()),
                model: Some("m2".to_string()),
            }
        );
        let no_choice = new_draft_choice(env, None, None);
        assert_eq!(no_choice.model, None);
        let reopened = new_draft_choice(env, None, Some(&saved_last));
        assert_eq!(reopened.model.as_deref(), Some("m2"));
        let thread = StoredModelChoice::from_thread("local", "m1");
        let from_thread = new_draft_choice(env, Some(&thread), Some(&saved_last));
        assert_eq!(from_thread.model.as_deref(), Some("m1"));
        let open_no_choice = new_draft_choice(env, Some(&StoredModelChoice::default()), None);
        assert_eq!(open_no_choice.provider_id.as_deref(), Some("local"));
        assert_eq!(open_no_choice.model, None);
    }

    #[test]
    fn b84_a22_p1_new_draft_with_no_choice_keeps_send_off_on_error_agent() {
        let ready_records = vec![ready("local", &[("m1", true)])];
        let settings = vec![setting("local", true)];
        let choice = new_draft_choice(view(&ready_records, &settings), None, None);
        assert_eq!(choice.provider_id.as_deref(), Some("local"));
        assert_eq!(choice.model, None);
        let draft = draft(choice.provider_id.as_deref(), choice.model.as_deref(), None);
        assert!(!draft_has_model_choice(&draft));
        let error_records = vec![record(
            "local",
            ProviderStatus::Error,
            vec![model_item("m1", true)],
        )];
        let env = view(&error_records, &settings);
        assert!(!provider_available(
            env,
            false,
            draft_has_model_choice(&draft),
            draft.configured_provider.as_deref()
        ));
    }

    #[test]
    fn b51_b84_low_missing_agent_with_error_agent_counts_no_model_choice() {
        let records = vec![record(
            "error-agent",
            ProviderStatus::Error,
            vec![model_item("m1", true)],
        )];
        let settings = vec![setting("error-agent", true)];
        let env = view(&records, &settings);
        let choice = new_draft_choice(env, None, Some(&last("gone", Some("m1"))));
        assert_eq!(choice, NewDraftChoice::default());
        assert!(!provider_available(env, false, true, Some("gone")));
        assert!(
            resolve_model_choice(
                env,
                &StoredModelChoice {
                    provider_id: choice.provider_id,
                    model: choice.model,
                },
                false
            )
            .is_none()
        );
    }

    #[test]
    fn b88_environment_without_provider_and_default_entry_choice() {
        let records = vec![
            ready("other", &[("o1", true)]),
            ready("local", &[("default", true)]),
        ];
        let settings = vec![setting("other", true), setting("local", true)];
        let env = view(&records, &settings);
        let missing = StoredModelChoice::from_last(&last("gone", Some("x")));
        let choice = new_draft_choice(env, Some(&missing), None);
        assert_eq!(choice.provider_id.as_deref(), Some("other"));
        assert_eq!(choice.model, None);
        let default_records = vec![ready("local", &[("default", true)])];
        let default_settings = vec![setting("local", true)];
        let default_env = view(&default_records, &default_settings);
        let open = stored(Some("local"), Some("default"));
        let choice = new_draft_choice(default_env, Some(&open), None);
        assert_eq!(choice.provider_id.as_deref(), Some("local"));
        assert_eq!(choice.model, None);
    }

    #[test]
    fn b8_b15_choosing_a_model_stores_it_and_default_entry_stores_no_fixed_id() {
        let base = draft(None, None, None);
        let chosen = with_draft_model_choice(&base, "local", "m2");
        assert_eq!(chosen.configured_provider.as_deref(), Some("local"));
        assert_eq!(chosen.model.as_deref(), Some("m2"));
        assert!(draft_has_model_choice(&chosen));
        let default_entry = with_draft_model_choice(&base, "local", "default");
        assert_eq!(default_entry.model, None);
        assert!(!draft_has_model_choice(&default_entry));
        assert_eq!(last_choice_for("local", "m2").model.as_deref(), Some("m2"));
        assert_eq!(last_choice_for("local", "default").model, None);
    }

    #[test]
    fn b84_provider_functions_read_the_record_fields() {
        let record = ready("local", &[("m1", true)]);
        assert!(record.permission_modes.is_empty());
        let settings = vec![LocalAgentSettings {
            display_name: Some(" My Agent ".to_string()),
            ..setting("local", true)
        }];
        assert_eq!(
            agent_display_name(&settings, Some("local")).as_deref(),
            Some("My Agent")
        );
        assert_eq!(agent_display_name(&[], Some("local")), None);
        assert_eq!(
            default_model_id(&[model_item("m1", false), model_item("m2", true)]).as_deref(),
            Some("m2")
        );
    }
}
