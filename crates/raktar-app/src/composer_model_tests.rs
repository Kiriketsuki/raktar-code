use super::*;
use crate::catalog_data::{ProjectRow, ThreadRow};
use crate::environment_data::EnvironmentViewData;
use crate::environment_parts::{EnvironmentParts, LocalAgentSettings};
use crate::model_choice::{ProviderData, provider_available};
use crate::shortcuts::Platform;
use serde_json::json;
use std::sync::Arc;

fn key(key: &str, modifiers: KeyModifiers) -> ComposerKeyAction {
    send_key_action(
        key,
        modifiers,
        false,
        false,
        SendShortcut::Enter,
        1,
        Platform::Other,
    )
}

#[test]
fn b26_b28_e10_a15_enter_sends_and_shift_alt_composition_repeat_do_not() {
    let none = KeyModifiers::default();
    assert_eq!(key("enter", none), ComposerKeyAction::Send);
    assert_eq!(key("a", none), ComposerKeyAction::Nothing);
    let shift = KeyModifiers {
        shift: true,
        ..none
    };
    let alt = KeyModifiers { alt: true, ..none };
    assert_eq!(key("enter", shift), ComposerKeyAction::LineBreak);
    assert_eq!(key("enter", alt), ComposerKeyAction::LineBreak);
    assert_eq!(
        send_key_action(
            "enter",
            none,
            true,
            false,
            SendShortcut::Enter,
            1,
            Platform::Other
        ),
        ComposerKeyAction::Nothing
    );
    assert_eq!(
        send_key_action(
            "enter",
            none,
            false,
            true,
            SendShortcut::Enter,
            1,
            Platform::Other
        ),
        ComposerKeyAction::Nothing
    );
    let primary = KeyModifiers {
        control: true,
        ..none
    };
    assert_eq!(key("enter", primary), ComposerKeyAction::Nothing);
}

#[test]
fn b20_b25_a9_three_settings_follow_the_line_count_and_platform_primary() {
    let none = KeyModifiers::default();
    let one = 1;
    let two = 2;
    let multiline = SendShortcut::PrimaryModifierEnterMultiline;
    let always = SendShortcut::PrimaryModifierEnterAlways;
    assert_eq!(
        send_key_action("enter", none, false, false, multiline, one, Platform::Other),
        ComposerKeyAction::Send
    );
    assert_eq!(
        send_key_action("enter", none, false, false, multiline, two, Platform::Other),
        ComposerKeyAction::LineBreak
    );
    assert_eq!(
        send_key_action("enter", none, false, false, always, one, Platform::Other),
        ComposerKeyAction::LineBreak
    );
    let windows = KeyModifiers {
        control: true,
        ..none
    };
    let mac = KeyModifiers {
        platform: true,
        ..none
    };
    for setting in [multiline, always] {
        assert_eq!(
            send_key_action(
                "enter",
                windows,
                false,
                false,
                setting,
                two,
                Platform::Other
            ),
            ComposerKeyAction::Send
        );
        assert_eq!(
            send_key_action("enter", mac, false, false, setting, two, Platform::MacOs),
            ComposerKeyAction::Send
        );
        assert_eq!(
            send_key_action(
                "enter",
                windows,
                false,
                false,
                setting,
                two,
                Platform::MacOs
            ),
            ComposerKeyAction::Nothing
        );
        assert_eq!(
            send_key_action("enter", mac, false, false, setting, two, Platform::Other),
            ComposerKeyAction::Nothing
        );
    }
}

#[test]
fn q1_other_primary_enter_does_nothing_on_both_platforms() {
    let none = KeyModifiers::default();
    let control = KeyModifiers {
        control: true,
        ..none
    };
    let platform = KeyModifiers {
        platform: true,
        ..none
    };
    for setting in [
        SendShortcut::Enter,
        SendShortcut::PrimaryModifierEnterMultiline,
        SendShortcut::PrimaryModifierEnterAlways,
    ] {
        assert_eq!(
            send_key_action("enter", control, false, false, setting, 2, Platform::MacOs),
            ComposerKeyAction::Nothing
        );
        assert_eq!(
            send_key_action("enter", platform, false, false, setting, 2, Platform::Other),
            ComposerKeyAction::Nothing
        );
    }
}

#[test]
fn b75_scroll_keys_follow_direction_modifiers_composition_and_empty_text() {
    let none = KeyModifiers::default();
    assert_eq!(
        timeline_scroll_action("pageup", none, false, false, true, false),
        ScrollAction::Leave
    );
    assert_eq!(
        timeline_scroll_action("pageup", none, false, false, false, false),
        ScrollAction::PageUp
    );
    assert_eq!(
        timeline_scroll_action("pagedown", none, false, false, false, false),
        ScrollAction::PageDown
    );
    assert_eq!(
        timeline_scroll_action(
            "pageup",
            KeyModifiers {
                shift: true,
                ..none
            },
            false,
            false,
            false,
            false
        ),
        ScrollAction::Leave
    );
    assert_eq!(
        timeline_scroll_action("home", none, false, true, false, false),
        ScrollAction::Home
    );
    assert_eq!(
        timeline_scroll_action("home", none, false, false, false, false),
        ScrollAction::Leave
    );
    assert_eq!(
        timeline_scroll_action("end", none, false, true, false, false),
        ScrollAction::End
    );
    assert_eq!(
        timeline_scroll_action("pageup", none, true, false, false, false),
        ScrollAction::Leave
    );
}

#[test]
fn b89_unfocused_text_and_paste_take_only_on_free_focus_without_alters() {
    let none = KeyModifiers::default();
    let other = Platform::Other;
    assert_eq!(
        unfocused_key_decision("a", none, true, other, FocusPlace::Free, 0),
        UnfocusedDecision::TypeText
    );
    assert_eq!(
        unfocused_key_decision("v", none, true, other, FocusPlace::Free, 0),
        UnfocusedDecision::TypeText
    );
    assert_eq!(
        unfocused_key_decision("a", none, true, other, FocusPlace::Control, 0),
        UnfocusedDecision::Leave
    );
    assert_eq!(
        unfocused_key_decision("a", none, true, other, FocusPlace::Free, 1),
        UnfocusedDecision::Leave
    );
    let ctrl_v = KeyModifiers {
        control: true,
        ..none
    };
    assert_eq!(
        unfocused_key_decision("v", ctrl_v, false, other, FocusPlace::Free, 0),
        UnfocusedDecision::Paste
    );
    assert_eq!(
        unfocused_key_decision("c", ctrl_v, false, other, FocusPlace::Free, 0),
        UnfocusedDecision::Leave
    );
    let alt_a = KeyModifiers { alt: true, ..none };
    assert_eq!(
        unfocused_key_decision("a", alt_a, true, other, FocusPlace::Free, 0),
        UnfocusedDecision::Leave
    );
    let shift_a = KeyModifiers {
        shift: true,
        ..none
    };
    assert_eq!(
        unfocused_key_decision("a", shift_a, true, other, FocusPlace::Free, 0),
        UnfocusedDecision::TypeText
    );
}

#[test]
fn b34_primary_only_matches_command_on_macos_and_control_elsewhere() {
    let none = KeyModifiers::default();
    let ctrl = KeyModifiers {
        control: true,
        ..none
    };
    let cmd = KeyModifiers {
        platform: true,
        ..none
    };
    let both = KeyModifiers {
        control: true,
        platform: true,
        ..none
    };
    assert!(primary_only(ctrl, Platform::Other));
    assert!(!primary_only(cmd, Platform::Other));
    assert!(!primary_only(both, Platform::Other));
    assert!(primary_only(cmd, Platform::MacOs));
    assert!(!primary_only(ctrl, Platform::MacOs));
    assert!(!primary_only(both, Platform::MacOs));
    for (platform, primary) in [(Platform::Other, ctrl), (Platform::MacOs, cmd)] {
        assert!(!primary_only(
            KeyModifiers {
                shift: true,
                ..primary
            },
            platform
        ));
        assert!(!primary_only(
            KeyModifiers {
                alt: true,
                ..primary
            },
            platform
        ));
        assert!(!primary_only(
            KeyModifiers {
                function: true,
                ..primary
            },
            platform
        ));
    }
}

#[test]
fn b89_unfocused_paste_requires_primary_alone_on_each_platform() {
    let none = KeyModifiers::default();
    let ctrl = KeyModifiers {
        control: true,
        ..none
    };
    let cmd = KeyModifiers {
        platform: true,
        ..none
    };
    let both = KeyModifiers {
        control: true,
        platform: true,
        ..none
    };
    for (platform, primary, wrong) in [(Platform::Other, ctrl, cmd), (Platform::MacOs, cmd, ctrl)] {
        assert_eq!(
            unfocused_key_decision("v", primary, false, platform, FocusPlace::Free, 0),
            UnfocusedDecision::Paste
        );
        let blocked = [
            KeyModifiers {
                shift: true,
                ..primary
            },
            KeyModifiers {
                alt: true,
                ..primary
            },
            KeyModifiers {
                function: true,
                ..primary
            },
            wrong,
            both,
        ];
        for modifiers in blocked {
            assert_eq!(
                unfocused_key_decision("v", modifiers, false, platform, FocusPlace::Free, 0),
                UnfocusedDecision::Leave
            );
        }
    }
}

#[test]
fn b90_activation_focus_keeps_selection_fields_parts_and_sidebar_row() {
    assert!(activation_focus_target(true, ActivationFocus::Free, 0));
    assert!(activation_focus_target(true, ActivationFocus::Control, 0));
    assert!(!activation_focus_target(false, ActivationFocus::Free, 0));
    assert!(!activation_focus_target(true, ActivationFocus::Free, 1));
    for focus in [
        ActivationFocus::OtherTextField,
        ActivationFocus::SidebarRowFromKey,
        ActivationFocus::TimelineSelection,
        ActivationFocus::NoticeText,
    ] {
        assert!(!activation_focus_target(true, focus, 0));
    }
}

#[test]
fn b17_b24_e3_limit_trims_and_counts_utf16_units() {
    assert_eq!(text_check(" \t\n"), TextCheck::Empty);
    assert_eq!(text_check(" hi "), TextCheck::Ok);
    let exact = format!(" {} ", "a".repeat(TEXT_LIMIT_UTF16));
    assert_eq!(text_check(&exact), TextCheck::Ok);
    let emoji = "😀".repeat(TEXT_LIMIT_UTF16 / 2 + 1);
    assert_eq!(text_check(&emoji), TextCheck::TooLong { excess: 2 });
    let too_long = "a".repeat(TEXT_LIMIT_UTF16 + 3);
    assert_eq!(text_check(&too_long), TextCheck::TooLong { excess: 3 });
    assert_eq!(trimmed_send_text("  hello\t"), "hello");
}

#[test]
fn b19_b22_delivery_reads_in_flight_run_from_projection() {
    let idle = json!({"runs": [{"run_id": "r1", "status": "completed"}]});
    assert!(!thread_has_in_flight_run(Some(&idle)));
    assert_eq!(
        delivery_for_projection(Some(&idle)),
        MessageDelivery::Automatic
    );
    for status in ["preparing", "starting", "running"] {
        let active = json!({"runs": [{"run_id": "r1", "status": status}]});
        assert!(thread_has_in_flight_run(Some(&active)));
        assert_eq!(
            delivery_for_projection(Some(&active)),
            MessageDelivery::Steer
        );
    }
    let queued = json!({"runs": [{"run_id": "r1", "status": "queued"}]});
    assert_eq!(
        delivery_for_projection(Some(&queued)),
        MessageDelivery::Automatic
    );
}

#[test]
fn b20_b84_a22_send_blocker_and_provider_availability() {
    assert_eq!(
        thread_send_blocker("  ", true, true),
        Some(SendBlocker::Blank)
    );
    assert_eq!(
        thread_send_blocker("hi", false, true),
        Some(SendBlocker::NoConnection)
    );
    assert_eq!(
        thread_send_blocker("hi", true, false),
        Some(SendBlocker::NoProvider)
    );
    assert_eq!(thread_send_blocker("hi", true, true), None);
    assert_eq!(
        thread_send_blocker(&"a".repeat(TEXT_LIMIT_UTF16 + 1), true, true),
        Some(SendBlocker::TooLong { excess: 1 })
    );
    assert!(availability(&EnvironmentViewData::NotReadYet, false, false));
    let error = environment("error", "local", true);
    assert!(!availability(&error, false, false));
    assert!(availability(&error, true, false));
    assert!(availability(&error, false, true));
    let warning = environment("warning", "local", true);
    assert!(availability(&warning, false, false));
    let disabled = environment("disabled", "local", false);
    assert!(!availability(&disabled, true, true));
}

fn availability(environment: &EnvironmentViewData, started: bool, model_choice: bool) -> bool {
    let data = ProviderData::from_environment(environment);
    provider_available(data.view(), started, model_choice, None)
}

#[test]
fn b51_p11_thread_row_with_empty_provider_uses_the_ready_agent() {
    let mut row = ThreadRow::plain("t1", "p1", "Thread");
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(vec![row.clone()]),
    };
    assert_eq!(thread_provider(&catalog, "t1"), None);
    let env = environment("ready", "local-acp", true);
    let data = ProviderData::from_environment(&env);
    let chosen = thread_provider(&catalog, "t1");
    let available = provider_available(data.view(), true, false, chosen);
    assert!(available);
    assert_eq!(
        send_blocker_from_check(TextCheck::Ok, true, available),
        None
    );
    row.provider = "local-acp".to_string();
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(vec![row]),
    };
    assert_eq!(thread_provider(&catalog, "t1"), Some("local-acp"));
}

fn environment(status: &str, provider: &str, enabled: bool) -> EnvironmentViewData {
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(crate::environment_bindings::KeyboardBindings::default()),
        provider_records: Arc::new(json!([{
            "provider_id": provider,
            "status": status,
            "found": true,
            "checked_at": "t",
            "sign_in_status": "unknown",
            "models": []
        }])),
        local_agent_settings: Arc::new(vec![LocalAgentSettings {
            provider_id: provider.to_string(),
            enabled,
            display_name: None,
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: Vec::new(),
        }]),
        startup_report: Arc::new(None),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

#[test]
fn b168_live_facts_take_catalog_threads_loaded_messages_queue_and_unknown() {
    let catalog = CatalogData {
        phase: CatalogPhase::Live,
        projects: Arc::new(vec![ProjectRow {
            project_id: "p".to_string(),
            title: "P".to_string(),
            workspace_root: String::new(),
            updated_at: None,
        }]),
        threads: Arc::new(vec![ThreadRow::plain("t1", "p", "T")]),
    };
    let projection = json!({
        "items": [{"item_id": "m1"}],
        "runs": [{"run_id": "r", "queued_message": {"message_id": "m2"}}]
    });
    let thread = ThreadData {
        environment_id: None,
        thread_id: "t1".to_string(),
        revision: 1,
        phase: ThreadPhase::Live,
        has_projection: true,
        failure: None,
        absent: false,
        title: None,
        note: None,
        projection: Some(Arc::new(projection)),
        item_overrides: None,
    };
    let facts = live_data_facts("env", &catalog, Some(&thread));
    assert!(facts.is_live);
    assert!(facts.held_thread_ids.contains("t1"));
    assert!(facts.message_ids["t1"].contains("m1"));
    assert!(facts.message_ids["t1"].contains("m2"));
    assert!(projection_has_message(thread.content(), "m2"));
    let unknown = ThreadData {
        absent: true,
        has_projection: false,
        projection: None,
        ..thread
    };
    let facts = live_data_facts("env", &catalog, Some(&unknown));
    assert!(facts.unknown_thread_ids.contains("t1"));
}

fn recovery_catalog(phase: CatalogPhase, thread_ids: &[&str]) -> CatalogData {
    CatalogData {
        phase,
        projects: Arc::new(Vec::new()),
        threads: Arc::new(
            thread_ids
                .iter()
                .map(|id| ThreadRow::plain(*id, "p", "T"))
                .collect(),
        ),
    }
}

fn recovery_thread(thread_id: &str, projection: serde_json::Value) -> ThreadData {
    ThreadData {
        environment_id: None,
        thread_id: thread_id.to_string(),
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
fn w2_recovery_facts_key_changes_only_for_new_facts() {
    let held = recovery_catalog(CatalogPhase::Held, &["t1"]);
    let live = recovery_catalog(CatalogPhase::Live, &["t1"]);
    let thread = recovery_thread("t1", json!({"items": [{"item_id": "m1"}]}));
    let same_thread = recovery_thread("t1", json!({"items": [{"item_id": "m2"}]}));
    let first = recovery_facts_key("env", &held, None);
    assert_ne!(first, recovery_facts_key("env", &live, None));
    let live_key = recovery_facts_key("env", &live, Some(&thread));
    assert_eq!(
        live_key,
        recovery_facts_key("env", &live, Some(&same_thread))
    );
    assert_ne!(
        live_key,
        recovery_facts_key("env", &live, Some(&recovery_thread("t2", json!({}))))
    );
    let unknown = ThreadData {
        absent: true,
        ..thread
    };
    assert_ne!(live_key, recovery_facts_key("env", &live, Some(&unknown)));
    let deleted = ThreadData {
        phase: ThreadPhase::Deleted,
        ..unknown
    };
    assert_ne!(live_key, recovery_facts_key("env", &live, Some(&deleted)));
}

#[test]
fn b161_b166_changed_environment_identity_detects_only_real_change() {
    assert_eq!(changed_environment_identity(None, None), None);
    assert_eq!(changed_environment_identity(None, Some("env-1")), None);
    assert_eq!(changed_environment_identity(Some("env-1"), None), None);
    assert_eq!(changed_environment_identity(Some(""), Some("env-1")), None);
    assert_eq!(
        changed_environment_identity(Some("env-1"), Some("   ")),
        None
    );
    assert_eq!(
        changed_environment_identity(Some(" env-1 "), Some("env-1")),
        None
    );
    assert_eq!(
        changed_environment_identity(Some("env-1"), Some("env-1")),
        None
    );
    assert_eq!(
        changed_environment_identity(Some("env-1"), Some("env-2")),
        Some("env-1")
    );
    let key = thread_text_key("env-1", "t1");
    assert!(thread_belongs_to_environment(Some(&key), "env-1"));
    assert!(!thread_belongs_to_environment(Some(&key), "env-2"));
    assert!(!thread_belongs_to_environment(None, "env-1"));
}
