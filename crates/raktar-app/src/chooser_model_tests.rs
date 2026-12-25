use super::*;
use crate::chooser_keys::{
    ChooserAction, ChooserKey, ChooserOpenState, OpenPanel, chooser_key_action,
};
use crate::composer_model::SendBlocker;
use crate::composer_texts;
use crate::local_state::Draft;
use crate::model_choice::LastModelChoice;
use raktar_client::{PermissionMode, ProviderModel, SignInStatus};

const LOCAL_MODES: [PermissionMode; 3] = [
    PermissionMode::AskFirst,
    PermissionMode::AcceptEdits,
    PermissionMode::Unrestricted,
];

fn record(
    id: &str,
    status: ProviderStatus,
    found: bool,
    message: Option<&str>,
    modes: &[PermissionMode],
    models: &[(&str, &str, bool)],
) -> ProviderRecord {
    let models = models
        .iter()
        .map(|(model_id, name, default)| ProviderModel {
            id: model_id.to_string(),
            name: name.to_string(),
            default_flag: Some(*default),
        })
        .collect();
    ProviderRecord {
        provider_id: id.to_string(),
        status,
        found,
        version: None,
        sign_in_status: SignInStatus::Unknown,
        message: message.map(str::to_string),
        checked_at: "2027-01-01T00:00:00Z".to_string(),
        models,
        permission_modes: modes.to_vec(),
    }
}

fn setting(id: &str, enabled: bool, name: Option<&str>) -> LocalAgentSettings {
    LocalAgentSettings {
        provider_id: id.to_string(),
        enabled,
        display_name: name.map(str::to_string),
        executable: String::new(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    }
}

struct Fixture {
    records: Vec<ProviderRecord>,
    settings: Vec<LocalAgentSettings>,
}

impl Fixture {
    fn new(records: Vec<ProviderRecord>, settings: Vec<LocalAgentSettings>) -> Self {
        Self { records, settings }
    }

    fn provider_view(&self) -> ProviderView<'_> {
        ProviderView::new(true, &self.records, &self.settings)
    }

    fn input<'a>(
        &'a self,
        context: ChoiceContext,
        notice_state: &'a AgentNoticeState,
    ) -> ChooserInput<'a> {
        ChooserInput {
            providers: self.provider_view(),
            context,
            connected: true,
            can_operate: true,
            check_running: false,
            text: ComposerTextState::Ok,
            has_project: true,
            sending: false,
            promoting: false,
            mode_command_pending: false,
            notice_state,
        }
    }
}

fn local_fixture(models: &[(&str, &str, bool)], modes: &[PermissionMode]) -> Fixture {
    Fixture::new(
        vec![record(
            "local",
            ProviderStatus::Ready,
            true,
            None,
            modes,
            models,
        )],
        vec![setting("local", true, Some("Local agent"))],
    )
}

fn draft_context(provider: Option<&str>, model: Option<&str>, mode: Option<&str>) -> ChoiceContext {
    ChoiceContext::Draft {
        choice: StoredModelChoice {
            provider_id: provider.map(str::to_string),
            model: model.map(str::to_string),
        },
        permission_mode: mode.map(str::to_string),
    }
}

fn thread_context(model: &str, mode: &str, pending: Option<PermissionMode>) -> ChoiceContext {
    ChoiceContext::Thread {
        choice: StoredModelChoice::from_thread("local", model),
        permission_mode: mode.to_string(),
        pending_mode: pending,
        has_data: true,
    }
}

#[test]
fn w3_thread_without_data_has_no_mode() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let context = ChoiceContext::Thread {
        choice: StoredModelChoice::from_thread("local", "m1"),
        permission_mode: String::new(),
        pending_mode: None,
        has_data: false,
    };
    let view = chooser_view_model(fixture.input(context, &notices));
    assert!(!view.mode_known);
    assert!(view.mode_rows.is_empty());
    assert_eq!(view.mode_label, None);
    assert_eq!(view.mode_placement, ModePlacement::BesideChooser);
    assert_eq!(view.send.reason, Some(SendBlocker::ThreadLoading));
    assert!(!view.send.enabled);
}

#[test]
fn w3_thread_record_without_or_unknown_mode_is_ask_first() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    for mode in ["", "future_mode"] {
        let view = chooser_view_model(fixture.input(thread_context("m1", mode, None), &notices));
        assert!(view.mode_known);
        assert_eq!(view.shown_mode, PermissionMode::AskFirst);
        assert_eq!(view.mode_label, Some("Ask first"));
        assert!(view.mode_rows[0].selected);
    }
}

#[test]
fn b6_a3_provider_line_shows_name_status_and_model_names() {
    let fixture = local_fixture(
        &[("m1", "First", true), ("m2", "Second", false)],
        &LOCAL_MODES,
    );
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(fixture.input(draft_context(None, None, None), &notices));
    assert_eq!(view.provider_line.name, "Local agent");
    assert_eq!(view.provider_line.status_words, Some("Ready"));
    assert_eq!(view.model_rows.len(), 2);
    assert_eq!(view.model_rows[0].name, "First");
    assert!(view.model_rows[0].selected);
    assert_eq!(view.model_rows[1].model_id, "m2");
    assert!(view.send.enabled);
    assert_eq!(view.model_rows[0].element_id, "chooser-model-0");
    assert_eq!(view.model_rows[1].element_id, "chooser-model-1");
}

#[test]
fn b8_a3_chooser_choice_shows_and_default_entry_is_unfixed() {
    let fixture = local_fixture(
        &[("m1", "First", true), ("m2", "Second", false)],
        &LOCAL_MODES,
    );
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(fixture.input(draft_context(None, Some("m2"), None), &notices));
    assert!(view.model_rows[1].selected);
    assert!(!view.model_rows[0].selected);
    let default_fixture = local_fixture(&[("default", "default", true)], &LOCAL_MODES);
    let view = chooser_view_model(
        default_fixture.input(draft_context(Some("local"), None, None), &notices),
    );
    assert!(view.model_rows[0].selected);
    assert_eq!(view.model_rows[0].model_id, "default");
}

#[test]
fn b85_a22_model_that_left_the_list_is_unavailable_and_kept() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(
        fixture.input(draft_context(Some("local"), Some("gone"), None), &notices),
    );
    assert_eq!(view.model_rows.len(), 2);
    assert_eq!(view.model_rows[0].model_id, "gone");
    assert_eq!(view.model_rows[0].state, ModelRowState::Unavailable);
    assert!(view.model_rows[0].selected);
    assert!(!view.model_rows[0].enabled);
    assert_eq!(
        view.model_rows[0].reason.as_deref(),
        Some(chooser_texts::MODEL_UNAVAILABLE_REASON)
    );
    assert!(view.model_rows[0].aria_label.contains("does not list"));
}

#[test]
fn b9_b80_thread_chooser_shows_thread_model_and_locks_other_models() {
    let fixture = local_fixture(
        &[("m1", "First", true), ("m2", "Second", false)],
        &LOCAL_MODES,
    );
    let notices = AgentNoticeState::new();
    let view =
        chooser_view_model(fixture.input(thread_context("m2", "unrestricted", None), &notices));
    assert!(view.model_rows[1].selected);
    assert_eq!(view.model_rows[1].state, ModelRowState::Current);
    assert!(view.model_rows[1].enabled);
    assert_eq!(view.model_rows[0].state, ModelRowState::Locked);
    assert!(!view.model_rows[0].enabled);
    assert_eq!(
        view.model_rows[0].reason.as_deref(),
        Some(chooser_texts::MODEL_LOCKED_REASON)
    );
}

#[test]
fn b10_a4_disabled_provider_shows_settings_and_disables_send() {
    let fixture = Fixture::new(
        vec![record(
            "local",
            ProviderStatus::Disabled,
            false,
            Some("off"),
            &LOCAL_MODES,
            &[("m1", "M1", true)],
        )],
        vec![setting("local", false, None)],
    );
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(fixture.input(draft_context(None, None, None), &notices));
    assert!(!view.provider_line.available);
    assert!(view.provider_line.show_settings_control);
    assert_eq!(view.send.reason, Some(SendBlocker::NoProvider));
}

#[test]
fn b84_a22_error_provider_needs_a_draft_model_choice() {
    let fixture = Fixture::new(
        vec![record(
            "local",
            ProviderStatus::Error,
            false,
            Some("bad path"),
            &LOCAL_MODES,
            &[("m1", "M1", true)],
        )],
        vec![setting("local", true, None)],
    );
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(fixture.input(draft_context(None, None, None), &notices));
    assert!(!view.send.enabled);
    assert!(view.provider_line.show_settings_control);
    let view =
        chooser_view_model(fixture.input(draft_context(Some("local"), Some("m1"), None), &notices));
    assert!(view.send.enabled);
    assert!(!view.provider_line.show_settings_control);
}

#[test]
fn b12_a5_draft_modes_order_and_label_below_composer() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(fixture.input(draft_context(None, None, None), &notices));
    assert_eq!(view.shown_mode, PermissionMode::Unrestricted);
    assert_eq!(view.mode_rows.len(), 3);
    assert_eq!(view.mode_rows[0].label, "Ask first");
    assert_eq!(view.mode_rows[1].label, "Accept edits");
    assert_eq!(view.mode_rows[2].label, "Unrestricted");
    assert_eq!(view.mode_placement, ModePlacement::BelowComposer);
    assert_eq!(view.mode_label, Some("Unrestricted"));
    let asked =
        chooser_view_model(fixture.input(draft_context(None, None, Some("ask_first")), &notices));
    assert!(asked.mode_rows[0].selected);
    assert_eq!(asked.mode_label, Some("Ask first"));
    let unknown =
        chooser_view_model(fixture.input(draft_context(None, None, Some("future_mode")), &notices));
    assert_eq!(unknown.shown_mode, PermissionMode::AskFirst);
    assert!(unknown.mode_rows[0].selected);
}

#[test]
fn owner_draft_with_unsupported_mode_shows_ask_first() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(
        fixture.input(draft_context(None, None, Some("routine_actions")), &notices),
    );
    assert_eq!(view.shown_mode, PermissionMode::AskFirst);
    assert!(view.mode_rows[0].selected);
    assert_eq!(view.mode_label, Some("Ask first"));
    assert!(
        view.mode_rows
            .iter()
            .all(|row| row.mode != PermissionMode::RoutineActions)
    );
}

#[test]
fn b12_a5_thread_mode_label_and_unsupported_mode_shows_ask_first() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let thread =
        chooser_view_model(fixture.input(thread_context("m1", "unrestricted", None), &notices));
    assert_eq!(thread.mode_placement, ModePlacement::ChooserOnly);
    assert!(thread.mode_label.is_none());
    let unsupported =
        chooser_view_model(fixture.input(thread_context("m1", "routine_actions", None), &notices));
    assert_eq!(unsupported.shown_mode, PermissionMode::AskFirst);
    assert!(unsupported.mode_rows[0].selected);
    assert!(
        unsupported
            .mode_rows
            .iter()
            .all(|row| row.mode != PermissionMode::RoutineActions)
    );
    assert_eq!(unsupported.mode_placement, ModePlacement::BesideChooser);
    assert_eq!(unsupported.mode_label, Some("Ask first"));
}

fn assert_send_case(
    fixture: &Fixture,
    notices: &AgentNoticeState,
    text: ComposerTextState,
    connected: bool,
    can_operate: bool,
    has_project: bool,
    want: Option<SendBlocker>,
) {
    let mut input = fixture.input(draft_context(None, None, None), notices);
    input.text = text;
    input.connected = connected;
    input.can_operate = can_operate;
    input.has_project = has_project;
    let view = chooser_view_model(input);
    assert_eq!(view.send.reason, want);
    assert_eq!(view.send.enabled, want.is_none());
    if let Some(reason) = want {
        assert!(view.send.reason_text.is_some());
        assert!(!composer_texts::send_disabled_reason(reason).is_empty());
    }
}

#[test]
fn b20_send_reasons_cover_blank_and_too_long_text() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    assert_send_case(
        &fixture,
        &notices,
        ComposerTextState::Blank,
        true,
        true,
        true,
        Some(SendBlocker::Blank),
    );
    assert_send_case(
        &fixture,
        &notices,
        ComposerTextState::TooLong { excess: 2 },
        true,
        true,
        true,
        Some(SendBlocker::TooLong { excess: 2 }),
    );
}

#[test]
fn b20_b61_send_reasons_cover_connection_scope_and_project() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let cases = [
        (
            ComposerTextState::Ok,
            false,
            true,
            true,
            Some(SendBlocker::NoConnection),
        ),
        (
            ComposerTextState::Ok,
            true,
            false,
            true,
            Some(SendBlocker::NoOperateScope),
        ),
        (
            ComposerTextState::Ok,
            true,
            true,
            false,
            Some(SendBlocker::NoProject),
        ),
    ];
    for (text, connected, can_operate, has_project, want) in cases {
        assert_send_case(
            &fixture,
            &notices,
            text,
            connected,
            can_operate,
            has_project,
            want,
        );
    }
}

#[test]
fn b15_mode_command_in_flight_blocks_a_second_send() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let mut input = fixture.input(
        thread_context("m1", "unrestricted", Some(PermissionMode::AskFirst)),
        &notices,
    );
    input.mode_command_pending = true;
    let view = chooser_view_model(input);
    assert_eq!(view.send.reason, Some(SendBlocker::ModeChangePending));
    assert_eq!(view.shown_mode, PermissionMode::AskFirst);
}

#[test]
fn b82_b83_notice_is_inside_the_chooser_view_model() {
    let fixture = Fixture::new(
        vec![record(
            "local",
            ProviderStatus::Error,
            false,
            Some("bad path"),
            &LOCAL_MODES,
            &[("m1", "M1", true)],
        )],
        vec![setting("local", true, Some("My agent"))],
    );
    let notices = AgentNoticeState::new();
    let mut input = fixture.input(draft_context(Some("local"), Some("m1"), None), &notices);
    input.check_running = true;
    let notice = chooser_view_model(input).agent_notice.expect("notice");
    assert_eq!(notice.agent_name, "My agent");
    assert_eq!(notice.message, "bad path");
    assert!(!notice.check_enabled);
}

#[test]
fn b91_arrows_home_end_and_space_choose_models() {
    let fixture = local_fixture(
        &[("m1", "First", true), ("m2", "Second", false)],
        &LOCAL_MODES,
    );
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(
        fixture.input(draft_context(Some("local"), Some("gone"), None), &notices),
    );
    let state = ChooserOpenState::open_models(&view.model_rows);
    assert_eq!(state.highlighted_id.as_deref(), Some("m1"));
    let (state, _) =
        chooser_key_action(&state, &view.model_rows, &view.mode_rows, ChooserKey::Down);
    assert_eq!(state.highlighted_id.as_deref(), Some("m2"));
    let (state, _) = chooser_key_action(&state, &view.model_rows, &view.mode_rows, ChooserKey::End);
    assert_eq!(state.highlighted_id.as_deref(), Some("m2"));
    let (state, _) =
        chooser_key_action(&state, &view.model_rows, &view.mode_rows, ChooserKey::Home);
    assert_eq!(state.highlighted_id.as_deref(), Some("m1"));
    let (state, action) =
        chooser_key_action(&state, &view.model_rows, &view.mode_rows, ChooserKey::Space);
    assert_eq!(state.panel, OpenPanel::None);
    assert_eq!(
        action,
        ChooserAction::ChooseModel {
            provider_id: "local".to_string(),
            model_id: "m1".to_string(),
        }
    );
}

#[test]
fn b91_mode_rows_keys_choose_a_mode() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let notices = AgentNoticeState::new();
    let view =
        chooser_view_model(fixture.input(thread_context("m1", "unrestricted", None), &notices));
    let modes = ChooserOpenState::open_modes(&view.mode_rows);
    assert_eq!(modes.highlighted_id.as_deref(), Some("unrestricted"));
    let (modes, _) = chooser_key_action(&modes, &view.model_rows, &view.mode_rows, ChooserKey::Up);
    assert_eq!(modes.highlighted_id.as_deref(), Some("accept_edits"));
    let (same, action) =
        chooser_key_action(&modes, &view.model_rows, &view.mode_rows, ChooserKey::Other);
    assert_eq!(same.panel, OpenPanel::Modes);
    assert_eq!(action, ChooserAction::None);
    let (_, action) =
        chooser_key_action(&modes, &view.model_rows, &view.mode_rows, ChooserKey::Enter);
    assert_eq!(
        action,
        ChooserAction::ChooseMode(PermissionMode::AcceptEdits)
    );
}

#[test]
fn b11_live_update_keeps_the_mark_on_the_model_id_not_the_place() {
    let fixture = local_fixture(
        &[("m1", "First", true), ("m2", "Second", false)],
        &LOCAL_MODES,
    );
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(fixture.input(draft_context(None, Some("m2"), None), &notices));
    let state = ChooserOpenState::open_models(&view.model_rows);
    assert_eq!(state.highlighted_id.as_deref(), Some("m2"));
    let new_fixture = local_fixture(
        &[
            ("m0", "Zero", false),
            ("m1", "First", true),
            ("m2", "Second", false),
        ],
        &LOCAL_MODES,
    );
    let view =
        chooser_view_model(new_fixture.input(draft_context(None, Some("m2"), None), &notices));
    let moved = state.reconcile(&view.model_rows, &view.mode_rows);
    assert_eq!(moved.highlighted_id.as_deref(), Some("m2"));
    assert!(view.model_rows[2].selected);
}

fn draft_from_choice(provider: Option<&str>, model: Option<&str>) -> Draft {
    Draft {
        draft_id: "draft-1".to_string(),
        environment_id: "env-1".to_string(),
        project_id: "project-1".to_string(),
        created_at_ms: 1,
        text: "hello".to_string(),
        configured_provider: provider.map(str::to_string),
        model: model.map(str::to_string),
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn assert_chooser_matches_send(
    fixture: &Fixture,
    open: Option<StoredModelChoice>,
    last: Option<LastModelChoice>,
) {
    let view = fixture.provider_view();
    let choice = model_choice::new_draft_choice(view, open.as_ref(), last.as_ref());
    let draft = draft_from_choice(choice.provider_id.as_deref(), choice.model.as_deref());
    let notices = AgentNoticeState::new();
    let shown = chooser_view_model(fixture.input(
        draft_context(
            draft.configured_provider.as_deref(),
            draft.model.as_deref(),
            None,
        ),
        &notices,
    ));
    let selected: Vec<&ModelRow> = shown.model_rows.iter().filter(|row| row.selected).collect();
    assert_eq!(selected.len(), 1);
    let sent =
        model_choice::resolve_model_choice(view, &StoredModelChoice::from_draft(&draft), false)
            .expect("send choice");
    assert_eq!(
        shown.provider_line.provider_id.as_deref(),
        Some(sent.provider_id.as_str())
    );
    assert_eq!(selected[0].model_id, sent.model_id);
}

#[test]
fn b51_p2_chooser_shows_the_choice_that_the_send_takes_over_the_b88_table() {
    let ready = local_fixture(
        &[("m1", "First", true), ("m2", "Second", false)],
        &LOCAL_MODES,
    );
    let last = LastModelChoice {
        provider_id: "local".to_string(),
        model: Some("m2".to_string()),
    };
    let open = StoredModelChoice {
        provider_id: Some("local".to_string()),
        model: Some("m1".to_string()),
    };
    assert_chooser_matches_send(&ready, Some(open.clone()), Some(last.clone()));
    assert_chooser_matches_send(&ready, None, Some(last.clone()));
    assert_chooser_matches_send(&ready, None, None);
    assert_chooser_matches_send(&ready, Some(StoredModelChoice::default()), Some(last));
}

#[test]
fn b51_p2_chooser_and_send_agree_when_the_agent_or_model_is_missing() {
    let left = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let open_left = StoredModelChoice {
        provider_id: Some("local".to_string()),
        model: Some("gone".to_string()),
    };
    assert_chooser_matches_send(&left, Some(open_left), None);
    let other = Fixture::new(
        vec![record(
            "other",
            ProviderStatus::Ready,
            true,
            None,
            &LOCAL_MODES,
            &[("o1", "O1", true)],
        )],
        vec![setting("other", true, Some("Other agent"))],
    );
    let last = LastModelChoice {
        provider_id: "gone".to_string(),
        model: Some("x".to_string()),
    };
    assert_chooser_matches_send(&other, None, Some(last));
}

#[test]
fn b84_a22_p1_new_draft_without_choice_stays_off_on_error_agent() {
    let ready = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let choice = model_choice::new_draft_choice(ready.provider_view(), None, None);
    assert_eq!(choice.provider_id.as_deref(), Some("local"));
    assert_eq!(choice.model, None);
    let error = Fixture::new(
        vec![record(
            "local",
            ProviderStatus::Error,
            false,
            Some("bad path"),
            &LOCAL_MODES,
            &[("m1", "First", true)],
        )],
        vec![setting("local", true, Some("Local agent"))],
    );
    let notices = AgentNoticeState::new();
    let view = chooser_view_model(error.input(
        draft_context(choice.provider_id.as_deref(), choice.model.as_deref(), None),
        &notices,
    ));
    assert_eq!(view.send.reason, Some(SendBlocker::NoProvider));
    assert!(!view.send.enabled);
}

#[test]
fn b51_p3_rows_have_at_most_one_selected_model_when_the_agent_is_missing() {
    let fixture = Fixture::new(
        vec![record(
            "other",
            ProviderStatus::Ready,
            true,
            None,
            &LOCAL_MODES,
            &[("o1", "O1", true)],
        )],
        vec![setting("other", true, Some("Other agent"))],
    );
    let notices = AgentNoticeState::new();
    let view =
        chooser_view_model(fixture.input(draft_context(Some("gone"), Some("x"), None), &notices));
    let selected: Vec<&ModelRow> = view.model_rows.iter().filter(|row| row.selected).collect();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].model_id, "o1");
    assert!(view.model_rows.iter().all(|row| row.model_id != "x"));
}

#[test]
fn b85_p3_rows_have_at_most_one_selected_model_when_the_model_left_the_list() {
    let fixture = local_fixture(
        &[("m1", "First", true), ("m2", "Second", false)],
        &LOCAL_MODES,
    );
    let notices = AgentNoticeState::new();
    let cases = [
        draft_context(None, None, None),
        draft_context(Some("local"), Some("m2"), None),
        draft_context(Some("local"), Some("gone"), None),
        thread_context("m2", "unrestricted", None),
    ];
    for context in cases {
        let view = chooser_view_model(fixture.input(context, &notices));
        let count = view.model_rows.iter().filter(|row| row.selected).count();
        assert!(count <= 1, "selected rows: {count}");
    }
}

#[test]
fn b86_promoting_draft_locks_the_controls() {
    let fixture = local_fixture(&[("m1", "First", false)], &[PermissionMode::AskFirst]);
    let state = AgentNoticeState::new();
    let context = draft_context(Some("local"), Some("m1"), None);
    let idle = chooser_view_model(fixture.input(context.clone(), &state));
    assert!(!idle.controls_locked);
    assert_eq!(idle.controls_lock_reason, None);
    let mut input = fixture.input(context, &state);
    input.promoting = true;
    let locked = chooser_view_model(input);
    assert!(locked.controls_locked);
    assert_eq!(
        locked.controls_lock_reason,
        Some(composer_texts::SEND_DISABLED_PROMOTING)
    );
}

#[test]
fn s2_sending_and_mode_command_lock_controls_with_reason() {
    let fixture = local_fixture(&[("m1", "First", true)], &LOCAL_MODES);
    let state = AgentNoticeState::new();
    let context = thread_context("m1", "ask_first", None);
    let idle = chooser_view_model(fixture.input(context.clone(), &state));
    assert!(!idle.controls_locked);
    assert_eq!(idle.controls_lock_reason, None);

    let mut sending = fixture.input(context.clone(), &state);
    sending.sending = true;
    let view = chooser_view_model(sending);
    assert!(view.controls_locked);
    assert_eq!(
        view.controls_lock_reason,
        Some(composer_texts::SEND_DISABLED_PENDING)
    );

    let mut mode_pending = fixture.input(context, &state);
    mode_pending.mode_command_pending = true;
    let view = chooser_view_model(mode_pending);
    assert!(view.controls_locked);
    assert_eq!(
        view.controls_lock_reason,
        Some(composer_texts::SEND_DISABLED_MODE_PENDING)
    );
}

#[test]
fn b57_b61_unloaded_draft_uses_stored_choice_for_send_and_checks_scope() {
    let state = AgentNoticeState::new();
    let unloaded = ProviderView::new(false, &[], &[]);
    let stored = draft_context(Some("local"), Some("m1"), None);
    let make_input = |can_operate: bool| ChooserInput {
        providers: unloaded,
        context: stored.clone(),
        connected: true,
        can_operate,
        check_running: false,
        text: ComposerTextState::Ok,
        has_project: true,
        sending: false,
        promoting: false,
        mode_command_pending: false,
        notice_state: &state,
    };
    let allowed = chooser_view_model(make_input(true));
    assert!(allowed.model_rows.is_empty());
    assert_eq!(allowed.provider_line.provider_id, None);
    assert!(allowed.send.enabled);
    let blocked = chooser_view_model(make_input(false));
    assert!(!blocked.send.enabled);
    assert_eq!(blocked.send.reason, Some(SendBlocker::NoOperateScope));
}
