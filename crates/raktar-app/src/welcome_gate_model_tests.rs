use super::*;

const ZERO: Duration = Duration::ZERO;

fn project(id: &str, root: &str) -> WelcomeProject {
    WelcomeProject {
        project_id: id.to_string(),
        workspace_root: root.to_string(),
    }
}

fn thread(
    id: &str,
    project_id: &str,
    has_user_message: bool,
    has_run_or_active_work: bool,
) -> WelcomeThread {
    WelcomeThread {
        thread_id: id.to_string(),
        project_id: project_id.to_string(),
        has_user_message,
        has_run_or_active_work,
    }
}

fn report_with_paths(
    startup_project: Option<&str>,
    project_created: Option<bool>,
    startup_thread: Option<&str>,
    thread_created: Option<bool>,
) -> WelcomeStartupReport {
    WelcomeStartupReport {
        start_folder: "/work".to_string(),
        startup_project: startup_project.map(str::to_string),
        startup_project_created: project_created,
        startup_thread: startup_thread.map(str::to_string),
        startup_thread_created: thread_created,
    }
}

fn empty_report() -> WelcomeStartupReport {
    report_with_paths(None, None, None, None)
}

fn record(
    status: ProviderStatus,
    found: bool,
    message: Option<&str>,
    version: Option<&str>,
    sign_in_status: SignInStatus,
) -> ProviderRecord {
    ProviderRecord {
        provider_id: "local-acp".to_string(),
        status,
        found,
        version: version.map(str::to_string),
        sign_in_status,
        message: message.map(str::to_string),
        checked_at: "2027-01-01T00:00:00Z".to_string(),
        models: Vec::new(),
        permission_modes: Vec::new(),
    }
}

fn checking_record() -> ProviderRecord {
    record(
        ProviderStatus::Warning,
        false,
        None,
        None,
        SignInStatus::Unknown,
    )
}

fn ready_record() -> ProviderRecord {
    record(
        ProviderStatus::Ready,
        true,
        Some("Ready to work"),
        Some("1.2.3"),
        SignInStatus::Unknown,
    )
}

fn base(
    local: LocalSettingsState,
    projects: Vec<WelcomeProject>,
    threads: Vec<WelcomeThread>,
    report: WelcomeStartupReport,
) -> WelcomeGateModel {
    WelcomeGateModel::new()
        .apply(WelcomeEvent::LocalSettings(local), ZERO)
        .apply(
            WelcomeEvent::Catalog {
                connection: 0,
                phase: CatalogPhase::Live,
                projects,
                threads,
            },
            ZERO,
        )
        .apply(
            WelcomeEvent::EnvironmentLive {
                connection: 0,
                live: true,
            },
            ZERO,
        )
        .apply(
            WelcomeEvent::StartupReport {
                connection: 0,
                report: Some(report),
            },
            ZERO,
        )
}

fn ready_base() -> WelcomeGateModel {
    base(
        LocalSettingsState::Ready,
        Vec::new(),
        Vec::new(),
        empty_report(),
    )
}

fn gate_parts(output: WelcomeOutput) -> WelcomeGateParts {
    match output {
        WelcomeOutput::Gate(parts) => parts,
        other => panic!("expected gate, got {other:?}"),
    }
}

fn permutations() -> Vec<[usize; 4]> {
    fn build(prefix: &mut Vec<usize>, out: &mut Vec<[usize; 4]>) {
        if prefix.len() == 4 {
            if let Ok(order) = <[usize; 4]>::try_from(prefix.as_slice()) {
                out.push(order);
            }
            return;
        }
        for fact in 0..4 {
            if !prefix.contains(&fact) {
                prefix.push(fact);
                build(prefix, out);
                prefix.pop();
            }
        }
    }
    let mut out = Vec::new();
    build(&mut Vec::new(), &mut out);
    out
}

fn apply_fact(
    model: WelcomeGateModel,
    fact: usize,
    projects: Vec<WelcomeProject>,
    threads: Vec<WelcomeThread>,
) -> WelcomeGateModel {
    match fact {
        0 => model.apply(WelcomeEvent::LocalSettings(LocalSettingsState::Ready), ZERO),
        1 => model.apply(
            WelcomeEvent::Catalog {
                connection: 0,
                phase: CatalogPhase::Live,
                projects,
                threads,
            },
            ZERO,
        ),
        2 => model.apply(
            WelcomeEvent::EnvironmentLive {
                connection: 0,
                live: true,
            },
            ZERO,
        ),
        3 => model.apply(
            WelcomeEvent::StartupReport {
                connection: 0,
                report: Some(empty_report()),
            },
            ZERO,
        ),
        _ => model,
    }
}

#[test]
fn b16_b17_b19_a9_every_fact_order_never_flashes_the_gate_or_home() {
    let orders = permutations();
    assert_eq!(orders.len(), 24);
    for order in orders {
        let mut model = WelcomeGateModel::new();
        for (index, fact) in order.into_iter().enumerate() {
            model = apply_fact(model, fact, Vec::new(), Vec::new());
            if index < 3 {
                assert_eq!(
                    model.output(ZERO),
                    WelcomeOutput::Pending,
                    "order {order:?}"
                );
            }
        }
        assert!(matches!(model.output(ZERO), WelcomeOutput::Gate(_)));
    }
    let projects = vec![project("p1", "/other")];
    for order in permutations() {
        let mut model = WelcomeGateModel::new();
        for (index, fact) in order.into_iter().enumerate() {
            model = apply_fact(model, fact, projects.clone(), Vec::new());
            if index < 3 {
                assert_eq!(
                    model.output(ZERO),
                    WelcomeOutput::Pending,
                    "order {order:?}"
                );
            }
        }
        assert_eq!(model.output(ZERO), WelcomeOutput::Skipped);
    }
}

#[test]
fn b20_route_and_settings_screen_own_render_and_gate_returns_on_home() {
    let model = ready_base().apply(WelcomeEvent::RouteHome(false), ZERO);
    assert_eq!(model.output(ZERO), WelcomeOutput::Skipped);
    let model = model.apply(WelcomeEvent::RouteHome(true), ZERO);
    assert!(matches!(model.output(ZERO), WelcomeOutput::Gate(_)));
    let model = model.apply(WelcomeEvent::SettingsScreenOpen(true), ZERO);
    assert_eq!(model.output(ZERO), WelcomeOutput::Skipped);
    let model = model.apply(WelcomeEvent::SettingsScreenOpen(false), ZERO);
    assert!(matches!(model.output(ZERO), WelcomeOutput::Gate(_)));
}

#[test]
fn b17_b18_a9_startup_project_counts_only_from_report_created_root() {
    let cases: Vec<(Option<&str>, Option<bool>, &str, bool)> = vec![
        (None, None, "", true),
        (Some("p1"), Some(true), "/work", true),
        (Some("p1"), Some(false), "/work", false),
        (Some("p1"), None, "/work", false),
        (Some("p1"), Some(true), "/other", false),
        (Some("p2"), Some(true), "/other", false),
    ];
    for (startup_project, created, root, needs_setup) in cases {
        let projects = if startup_project == Some("p1") || !root.is_empty() {
            vec![project("p1", root)]
        } else {
            Vec::new()
        };
        let report = report_with_paths(startup_project, created, None, None);
        let model = base(LocalSettingsState::Ready, projects, Vec::new(), report);
        let gate = matches!(model.output(ZERO), WelcomeOutput::Gate(_));
        assert_eq!(
            gate, needs_setup,
            "case {startup_project:?} {created:?} {root}"
        );
    }
}

#[test]
fn b18_startup_thread_counts_only_when_created_and_unused() {
    let cases: Vec<(Option<bool>, bool, bool, bool)> = vec![
        (Some(true), false, false, true),
        (Some(false), false, false, false),
        (None, false, false, false),
        (Some(true), true, false, false),
        (Some(true), false, true, false),
    ];
    for (created, user_message, active_work, needs_setup) in cases {
        let projects = vec![project("p1", "/work")];
        let threads = vec![thread("t1", "p1", user_message, active_work)];
        let report = report_with_paths(Some("p1"), Some(true), Some("t1"), created);
        let model = base(LocalSettingsState::Ready, projects, threads, report);
        let gate = matches!(model.output(ZERO), WelcomeOutput::Gate(_));
        assert_eq!(
            gate, needs_setup,
            "case {created:?} {user_message} {active_work}"
        );
    }
}

#[test]
fn b17_b19_extra_project_or_thread_skips_the_gate() {
    let projects = vec![project("p1", "/work"), project("p2", "/other")];
    let report = report_with_paths(Some("p1"), Some(true), Some("t1"), Some(true));
    let threads = vec![thread("t1", "p1", false, false)];
    let model = base(
        LocalSettingsState::Ready,
        projects,
        threads.clone(),
        report.clone(),
    );
    assert_eq!(model.output(ZERO), WelcomeOutput::Skipped);
    let projects = vec![project("p1", "/work")];
    let threads = vec![
        thread("t1", "p1", false, false),
        thread("t2", "p1", false, false),
    ];
    let model = base(LocalSettingsState::Ready, projects, threads, report);
    assert_eq!(model.output(ZERO), WelcomeOutput::Skipped);
}

#[test]
fn b21_b22_b38_agent_row_shows_name_fields_and_checking_note() {
    let model = base(
        LocalSettingsState::Ready,
        Vec::new(),
        Vec::new(),
        empty_report(),
    );
    let parts = gate_parts(model.clone().output(ZERO));
    assert_eq!(parts.agent_name, welcome_gate_texts::DEFAULT_AGENT_NAME);
    assert_eq!(parts.agent_status, WelcomeAgentStatus::Checking);
    assert!(parts.checking_note_visible);
    assert!(parts.message.is_none() && parts.version.is_none());
    let model = model.apply(
        WelcomeEvent::Agent {
            settings: WelcomeAgentSettings {
                display_name: Some("  My Agent  ".to_string()),
                enabled: true,
            },
            record: Some(checking_record()),
        },
        ZERO,
    );
    let parts = gate_parts(model.output(ZERO));
    assert_eq!(parts.agent_name, "My Agent");
    assert_eq!(parts.agent_status, WelcomeAgentStatus::Checking);
    assert!(parts.checking_note_visible);
}

#[test]
fn b21_b38_agent_row_shows_warning_fields() {
    let model = base(
        LocalSettingsState::Ready,
        Vec::new(),
        Vec::new(),
        empty_report(),
    );
    let warning = record(
        ProviderStatus::Warning,
        true,
        Some("Sign-in is needed"),
        Some("2.0.1"),
        SignInStatus::Unauthenticated,
    );
    let model = model.apply(
        WelcomeEvent::Agent {
            settings: WelcomeAgentSettings {
                display_name: Some("   ".to_string()),
                enabled: true,
            },
            record: Some(warning),
        },
        ZERO,
    );
    let parts = gate_parts(model.output(ZERO));
    assert_eq!(parts.agent_name, welcome_gate_texts::DEFAULT_AGENT_NAME);
    assert_eq!(parts.agent_status, WelcomeAgentStatus::Warning);
    assert!(!parts.checking_note_visible);
    assert_eq!(parts.message.as_deref(), Some("Sign-in is needed"));
    assert_eq!(parts.version.as_deref(), Some("2.0.1"));
    assert_eq!(parts.sign_in_status, SignInStatus::Unauthenticated);
}

#[test]
fn b21_cut_long_agent_message_and_version_as_plain_text() {
    let long_message: String = "é".repeat(AGENT_TEXT_MAX_CHARS + 5);
    let long_version: String = "9".repeat(AGENT_TEXT_MAX_CHARS + 10);
    let warning = record(
        ProviderStatus::Warning,
        true,
        Some(&long_message),
        Some(&long_version),
        SignInStatus::Unknown,
    );
    let model = ready_base().apply(
        WelcomeEvent::Agent {
            settings: WelcomeAgentSettings::default(),
            record: Some(warning),
        },
        ZERO,
    );
    let parts = gate_parts(model.output(ZERO));
    let message = parts.message.expect("cut message");
    assert_eq!(message.chars().count(), AGENT_TEXT_MAX_CHARS + 3);
    assert!(message.ends_with("..."));
    let version = parts.version.expect("cut version");
    assert_eq!(version.chars().count(), AGENT_TEXT_MAX_CHARS + 3);
    assert!(version.ends_with("..."));
}

#[test]
fn b23_b24_b25_e15_start_actions_follow_provider_readiness() {
    let model = ready_base().apply(
        WelcomeEvent::Agent {
            settings: WelcomeAgentSettings::default(),
            record: None,
        },
        ZERO,
    );
    let parts = gate_parts(model.clone().output(ZERO));
    assert!(!parts.primary_enabled);
    assert!(parts.start_without_agent_visible);
    let model = model.apply(
        WelcomeEvent::Agent {
            settings: WelcomeAgentSettings::default(),
            record: Some(ready_record()),
        },
        ZERO,
    );
    let parts = gate_parts(model.clone().output(ZERO));
    assert!(parts.primary_enabled);
    assert!(!parts.start_without_agent_visible);
    assert!(!parts.checking_note_visible);
    let ignored = model.clone().apply(WelcomeEvent::StartWithoutAgent, ZERO);
    assert!(matches!(ignored.output(ZERO), WelcomeOutput::Gate(_)));
    let started = model.apply(WelcomeEvent::Start, ZERO);
    assert_eq!(started.output(ZERO), WelcomeOutput::Skipped);
}

#[test]
fn b24_b25_start_without_agent_leaves_gate_and_ignores_workspace_changes() {
    let model = ready_base();
    let model = model.apply(WelcomeEvent::StartWithoutAgent, ZERO);
    assert_eq!(model.output(ZERO), WelcomeOutput::Skipped);
    let changed = model.apply(
        WelcomeEvent::Catalog {
            connection: 0,
            phase: CatalogPhase::Live,
            projects: Vec::new(),
            threads: Vec::new(),
        },
        Duration::from_secs(10),
    );
    assert_eq!(
        changed.output(Duration::from_secs(10)),
        WelcomeOutput::Skipped
    );
    assert!(matches!(ready_base().output(ZERO), WelcomeOutput::Gate(_)));
}

#[test]
fn b26_provider_update_changes_gate_at_once() {
    let model = ready_base().apply(
        WelcomeEvent::Agent {
            settings: WelcomeAgentSettings::default(),
            record: Some(ready_record()),
        },
        ZERO,
    );
    assert!(gate_parts(model.clone().output(ZERO)).primary_enabled);
    let failed = record(
        ProviderStatus::Error,
        false,
        Some("Not found on the PATH"),
        None,
        SignInStatus::Unknown,
    );
    let model = model.apply(
        WelcomeEvent::Agent {
            settings: WelcomeAgentSettings::default(),
            record: Some(failed),
        },
        ZERO,
    );
    let parts = gate_parts(model.output(ZERO));
    assert_eq!(parts.agent_status, WelcomeAgentStatus::Error);
    assert!(!parts.primary_enabled);
    assert!(parts.start_without_agent_visible);
    assert_eq!(parts.message.as_deref(), Some("Not found on the PATH"));
}

#[test]
fn b51_open_providers_control_shows_only_when_agent_on_and_not_ready() {
    let scenario = |enabled: bool, record: Option<ProviderRecord>| {
        ready_base()
            .apply(
                WelcomeEvent::Agent {
                    settings: WelcomeAgentSettings {
                        display_name: None,
                        enabled,
                    },
                    record,
                },
                ZERO,
            )
            .output(ZERO)
    };
    let parts = gate_parts(scenario(true, None));
    assert!(parts.open_providers_visible);
    let parts = gate_parts(scenario(true, Some(checking_record())));
    assert!(parts.open_providers_visible);
    let parts = gate_parts(scenario(true, Some(ready_record())));
    assert!(!parts.open_providers_visible);
    let disabled = record(
        ProviderStatus::Disabled,
        false,
        Some("Disabled"),
        None,
        SignInStatus::Unknown,
    );
    let parts = gate_parts(scenario(false, Some(disabled)));
    assert!(!parts.open_providers_visible);
}

#[test]
fn e13_local_settings_failure_retry_disables_until_result() {
    let model = WelcomeGateModel::new().apply(
        WelcomeEvent::LocalSettings(LocalSettingsState::Failed),
        ZERO,
    );
    assert_eq!(
        model.output(ZERO),
        WelcomeOutput::RecoveryRetry {
            retry_enabled: true
        }
    );
    let model = model.apply(WelcomeEvent::Retry, ZERO);
    assert_eq!(
        model.output(ZERO),
        WelcomeOutput::RecoveryRetry {
            retry_enabled: false
        }
    );
    let failed = model.clone().apply(
        WelcomeEvent::LocalSettings(LocalSettingsState::Failed),
        ZERO,
    );
    assert_eq!(
        failed.output(ZERO),
        WelcomeOutput::RecoveryRetry {
            retry_enabled: true
        }
    );
    let retried = failed.apply(WelcomeEvent::Retry, ZERO);
    let ready = retried.apply(
        WelcomeEvent::LocalSettings(LocalSettingsState::Ready),
        Duration::from_secs(5),
    );
    assert_eq!(ready.output(Duration::from_secs(5)), WelcomeOutput::Pending);
}

#[test]
fn e14_four_seconds_start_when_local_settings_ready() {
    let model = WelcomeGateModel::new();
    assert_eq!(
        model.clone().output(Duration::from_secs(10)),
        WelcomeOutput::Pending
    );
    let model = model.apply(
        WelcomeEvent::LocalSettings(LocalSettingsState::Ready),
        Duration::from_secs(10),
    );
    assert_eq!(
        model.output(Duration::from_secs(13)),
        WelcomeOutput::Pending
    );
    assert_eq!(
        model.output(Duration::from_secs(14)),
        WelcomeOutput::RecoveryReload
    );
    let recovered = model.apply(
        WelcomeEvent::StartupReport {
            connection: 0,
            report: Some(empty_report()),
        },
        Duration::from_secs(14),
    );
    assert_eq!(
        recovered.output(Duration::from_secs(14)),
        WelcomeOutput::RecoveryReload
    );
    let still_partial = recovered.apply(
        WelcomeEvent::EnvironmentLive {
            connection: 0,
            live: true,
        },
        Duration::from_secs(14),
    );
    assert_eq!(
        still_partial.output(Duration::from_secs(14)),
        WelcomeOutput::RecoveryReload
    );
    let catalog = still_partial.apply(
        WelcomeEvent::Catalog {
            connection: 0,
            phase: CatalogPhase::Live,
            projects: Vec::new(),
            threads: Vec::new(),
        },
        Duration::from_secs(14),
    );
    assert!(matches!(
        catalog.output(Duration::from_secs(14)),
        WelcomeOutput::Gate(_)
    ));
}

#[test]
fn e14_data_after_notice_clears_it_and_reload_restarts_timer() {
    let pending =
        WelcomeGateModel::new().apply(WelcomeEvent::LocalSettings(LocalSettingsState::Ready), ZERO);
    assert_eq!(
        pending.clone().output(Duration::from_secs(4)),
        WelcomeOutput::RecoveryReload
    );
    let reloaded = pending.apply(WelcomeEvent::Reload, Duration::from_secs(4));
    assert_eq!(
        reloaded.output(Duration::from_secs(4)),
        WelcomeOutput::Pending
    );
    let reloaded = reloaded.apply(
        WelcomeEvent::LocalSettings(LocalSettingsState::Ready),
        Duration::from_secs(4),
    );
    assert_eq!(
        reloaded.output(Duration::from_secs(7)),
        WelcomeOutput::Pending
    );
    assert_eq!(
        reloaded.output(Duration::from_secs(8)),
        WelcomeOutput::RecoveryReload
    );
    let arrived = reloaded
        .clone()
        .apply(
            WelcomeEvent::StartupReport {
                connection: 1,
                report: Some(empty_report()),
            },
            Duration::from_secs(8),
        )
        .apply(
            WelcomeEvent::EnvironmentLive {
                connection: 1,
                live: true,
            },
            Duration::from_secs(8),
        )
        .apply(
            WelcomeEvent::Catalog {
                connection: 1,
                phase: CatalogPhase::Live,
                projects: Vec::new(),
                threads: Vec::new(),
            },
            Duration::from_secs(8),
        );
    assert!(matches!(
        arrived.output(Duration::from_secs(8)),
        WelcomeOutput::Gate(_)
    ));
}

#[test]
fn e14_e13_settings_open_and_route_other_suppress_reload_notice() {
    let failed = WelcomeGateModel::new().apply(
        WelcomeEvent::LocalSettings(LocalSettingsState::Failed),
        ZERO,
    );
    let settings_open = failed
        .clone()
        .apply(WelcomeEvent::SettingsScreenOpen(true), ZERO);
    assert_eq!(settings_open.output(ZERO), WelcomeOutput::Skipped);
    let closed = settings_open.apply(WelcomeEvent::SettingsScreenOpen(false), ZERO);
    assert_eq!(
        closed.output(ZERO),
        WelcomeOutput::RecoveryRetry {
            retry_enabled: true
        }
    );
    let pending =
        WelcomeGateModel::new().apply(WelcomeEvent::LocalSettings(LocalSettingsState::Ready), ZERO);
    let other_route = pending
        .clone()
        .apply(WelcomeEvent::RouteHome(false), Duration::from_secs(4));
    assert_eq!(
        other_route.output(Duration::from_secs(4)),
        WelcomeOutput::Skipped
    );
    let settings = pending.apply(
        WelcomeEvent::SettingsScreenOpen(true),
        Duration::from_secs(4),
    );
    assert_eq!(
        settings.output(Duration::from_secs(4)),
        WelcomeOutput::Skipped
    );
}

#[test]
fn welcome_startup_report_parse_accepts_optional_fields_and_rejects_bad_types() {
    let value = serde_json::json!({
        "start_folder": "/work",
        "start_folder_name": "work",
        "startup_project": "p1",
        "startup_project_created": true,
        "startup_thread": "t1",
        "startup_thread_created": true
    });
    let report = WelcomeStartupReport::from_value(&value).expect("report");
    assert_eq!(report.start_folder, "/work");
    assert_eq!(report.startup_project.as_deref(), Some("p1"));
    assert_eq!(report.startup_project_created, Some(true));
    assert_eq!(report.startup_thread.as_deref(), Some("t1"));
    assert_eq!(report.startup_thread_created, Some(true));
    let empty = serde_json::json!({"start_folder": "/work", "start_folder_name": "work"});
    let report = WelcomeStartupReport::from_value(&empty).expect("empty report");
    assert!(report.startup_project.is_none() && report.startup_thread.is_none());
    assert!(
        WelcomeStartupReport::from_value(&serde_json::json!({"start_folder_name": "work"}))
            .is_none()
    );
    let bad = serde_json::json!({"start_folder": "/work", "startup_project_created": "yes"});
    assert!(WelcomeStartupReport::from_value(&bad).is_none());
}

#[test]
fn o1_o2_finished_mark_keeps_the_gate_final_and_stops_fact_sync() {
    let mut skipped = base(
        LocalSettingsState::Ready,
        vec![project("p1", "/other")],
        Vec::new(),
        empty_report(),
    );
    assert!(skipped.needs_fact_sync());
    assert_eq!(skipped.decide(ZERO), WelcomeOutput::Skipped);
    assert!(skipped.is_finished());
    assert!(!skipped.needs_fact_sync());
    let changed = skipped.apply(
        WelcomeEvent::Catalog {
            connection: 0,
            phase: CatalogPhase::Live,
            projects: Vec::new(),
            threads: Vec::new(),
        },
        ZERO,
    );
    assert_eq!(changed.output(ZERO), WelcomeOutput::Skipped);
    let mut started = ready_base();
    assert!(started.needs_fact_sync());
    started = started.apply(WelcomeEvent::StartWithoutAgent, ZERO);
    assert!(started.is_finished());
    assert!(!started.needs_fact_sync());
    assert_eq!(started.output(ZERO), WelcomeOutput::Skipped);
}

#[test]
fn o3_settings_open_skip_does_not_finish_the_gate() {
    let model = base(
        LocalSettingsState::Ready,
        vec![project("p1", "/other")],
        Vec::new(),
        empty_report(),
    );
    let mut settings = model.apply(WelcomeEvent::SettingsScreenOpen(true), ZERO);
    assert_eq!(settings.decide(ZERO), WelcomeOutput::Skipped);
    assert!(!settings.is_finished());
    assert!(settings.needs_fact_sync());
    let mut closed = settings.apply(WelcomeEvent::SettingsScreenOpen(false), ZERO);
    assert_eq!(closed.decide(ZERO), WelcomeOutput::Skipped);
    assert!(closed.is_finished());
}
