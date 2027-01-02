use std::sync::Arc;
use std::time::{Duration, Instant};

use raktar_app::environment_data::{
    EnvironmentAction, EnvironmentDataController, EnvironmentEvent, EnvironmentPhase,
    EnvironmentViewData, SubscriptionToken,
};
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentVariable};
use raktar_app::shell_connection::StreamNotice;
use raktar_app::shortcuts::{effective_sidebar_toggle_chord, effective_sidebar_toggle_chords};
use raktar_client::ClientError;
use raktar_wire::{
    EnvironmentPart::{
        self, EnvironmentProfile, KeyboardBindings, LocalAgentSettings, ProviderRecords,
        ServerSettings, StartupReport,
    },
    EnvironmentSnapshot, EnvironmentUpdate, ErrorPayload, ErrorTag,
};
use serde_json::{Value, json};

fn profile(name: &str) -> Value {
    json!({"environment_identity": "env-1", "display_name": name, "platform": {"os": "windows", "architecture": "x86_64"}, "server_version": env!("CARGO_PKG_VERSION"), "protocol_version": 1})
}

fn settings(name: &str) -> Value {
    json!({"display_name": name})
}

fn binding(action: &str, chord: &str) -> Value {
    json!({"action": action, "chord": chord})
}

fn bindings(effective: Vec<Value>) -> Value {
    json!({"effective": effective, "problems": []})
}

fn record(id: &str, model: &str) -> Value {
    json!({"provider_id": id, "status": "ready", "found": true, "sign_in_status": "authenticated", "checked_at": "t", "models": [{"id": "m1", "name": model}]})
}

fn variable(name: &str, value: &str, sensitive: bool, redacted: bool) -> Value {
    json!({"name": name, "value": value, "sensitive": sensitive, "redacted": redacted})
}

fn agent_settings(environment_variables: Vec<Value>) -> Value {
    agent_settings_with("serve", environment_variables)
}

fn agent_settings_with(argument: &str, environment_variables: Vec<Value>) -> Value {
    json!([{"provider_id": "local", "enabled": true, "display_name": "Agent", "executable": "agent", "arguments": [argument], "environment_variables": environment_variables}])
}

fn report() -> Value {
    json!({"start_folder": "C:/work", "start_folder_name": "work", "startup_project": "p1"})
}

fn snapshot() -> EnvironmentSnapshot {
    EnvironmentSnapshot {
        environment_profile: profile("Workstation"),
        server_settings: settings("Workstation"),
        keyboard_bindings: bindings(vec![binding("sidebar_show_hide", "primary+b")]),
        provider_records: json!([record("local", "Agent Model")]),
        local_agent_settings: json!([]),
        startup_report: None,
    }
}

fn fresh_snapshot() -> EnvironmentSnapshot {
    let mut snap = snapshot();
    snap.environment_profile = profile("Fresh");
    snap.server_settings = settings("Fresh");
    snap.provider_records = json!([record("other", "Other Model")]);
    snap.startup_report = Some(report());
    snap
}

fn subscribe_token(actions: &[EnvironmentAction]) -> SubscriptionToken {
    match actions {
        [EnvironmentAction::Subscribe(token)] => *token,
        other => panic!("expected one subscribe action, got {other:?}"),
    }
}

fn started_at(now: Instant) -> (EnvironmentDataController, SubscriptionToken) {
    let (controller, actions) =
        EnvironmentDataController::new().apply(EnvironmentEvent::Connected, now);
    (controller, subscribe_token(&actions))
}

fn snap_event(token: SubscriptionToken, snapshot: EnvironmentSnapshot) -> EnvironmentEvent {
    EnvironmentEvent::Snapshot(token, Box::new(snapshot))
}

fn part_event(token: SubscriptionToken, part: EnvironmentPart, value: Value) -> EnvironmentEvent {
    EnvironmentEvent::Update(token, EnvironmentUpdate { part, value })
}

fn live_controller() -> (EnvironmentDataController, SubscriptionToken) {
    let now = Instant::now();
    let (controller, token) = started_at(now);
    let (controller, actions) = controller.apply(snap_event(token, snapshot()), now);
    assert!(actions.is_empty(), "unexpected actions: {actions:?}");
    (controller, token)
}

fn view_parts(controller: &EnvironmentDataController) -> Arc<EnvironmentParts> {
    match controller.view() {
        EnvironmentViewData::Live(parts) | EnvironmentViewData::NotLive(parts) => Arc::clone(parts),
        EnvironmentViewData::NotReadYet => panic!("expected environment data"),
    }
}

fn assert_only_part_changed(
    before: &EnvironmentParts,
    after: &EnvironmentParts,
    changed: EnvironmentPart,
) {
    macro_rules! check {
        ($field:ident, $part:ident) => {
            assert_eq!(
                Arc::ptr_eq(&before.$field, &after.$field),
                changed != EnvironmentPart::$part
            );
        };
    }
    check!(environment_profile, EnvironmentProfile);
    check!(server_settings, ServerSettings);
    check!(keyboard_bindings, KeyboardBindings);
    check!(provider_records, ProviderRecords);
    check!(local_agent_settings, LocalAgentSettings);
    check!(startup_report, StartupReport);
}

fn update_live(
    c: EnvironmentDataController,
    t: SubscriptionToken,
    part: EnvironmentPart,
    value: Value,
) -> (
    EnvironmentDataController,
    Arc<EnvironmentParts>,
    Vec<EnvironmentAction>,
) {
    let now = Instant::now();
    let before = view_parts(&c);
    let (c, actions) = c.apply(part_event(t, part, value), now);
    let after = view_parts(&c);
    assert_eq!(c.view().phase(), EnvironmentPhase::Live);
    assert_only_part_changed(&before, &after, part);
    (c, after, actions)
}

#[test]
fn b148_b153_b160_b166_new_connection_subscribes_and_takes_full_snapshot() {
    let now = Instant::now();
    let (mut c, first) = started_at(now);
    let early = part_event(first, ServerSettings, settings("Too Early"));
    let (next, actions) = c.apply(early, now);
    c = next;
    assert!(actions.is_empty() && c.view().parts().is_none());
    let (next, actions) = c.apply(snap_event(first, snapshot()), now);
    c = next;
    assert!(actions.is_empty());
    let parts = view_parts(&c);
    assert_eq!(parts.environment_profile["environment_identity"], "env-1");
    assert_eq!(parts.server_settings["display_name"], "Workstation");
    assert_eq!(parts.keyboard_bindings.effective.len(), 1);
    let record_count = parts.provider_records.as_array().map(|items| items.len());
    assert_eq!(record_count, Some(1));
    assert!((*parts.startup_report).is_none());
    let (next, _) = c.apply(EnvironmentEvent::ConnectionLost, now);
    c = next;
    let (next, actions) = c.apply(EnvironmentEvent::Connected, now);
    c = next;
    let second = subscribe_token(&actions);
    assert_ne!(first, second);
    let (next, _) = c.apply(snap_event(second, fresh_snapshot()), now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::Live);
    let fresh = view_parts(&c);
    assert_eq!(fresh.environment_profile["display_name"], "Fresh");
    assert_eq!(fresh.provider_records[0]["provider_id"], "other");
    assert!(
        (*fresh.startup_report)
            .as_ref()
            .is_some_and(|report| report["start_folder_name"] == "work")
    );
}

#[test]
fn b148_b160_view_has_three_states_and_not_read_yet_is_no_empty_data() {
    let now = Instant::now();
    let controller = EnvironmentDataController::new();
    assert_eq!(controller.view().phase(), EnvironmentPhase::NotReadYet);
    assert!(controller.view().parts().is_none() && controller.view().keyboard_bindings().is_none());
    let (mut c, first) = started_at(now);
    let (next, _) = c.apply(EnvironmentEvent::ConnectionLost, now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::NotReadYet);
    assert!(c.view().parts().is_none());
    let (next, actions) = c.apply(EnvironmentEvent::Connected, now);
    c = next;
    let second = subscribe_token(&actions);
    assert_ne!(first, second);
    let (next, _) = c.apply(snap_event(second, snapshot()), now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::Live);
    let live = view_parts(&c);
    let (next, _) = c.apply(EnvironmentEvent::ConnectionLost, now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::NotLive);
    assert!(c.view().parts().is_some() && Arc::ptr_eq(&live, &view_parts(&c)));
}

#[test]
fn b155_b156_update_replaces_only_the_environment_profile() {
    let (c, t) = live_controller();
    let (_, after, acts) = update_live(c, t, EnvironmentProfile, profile("Renamed"));
    assert!(acts.is_empty());
    assert_eq!(after.environment_profile["display_name"], "Renamed");
}

#[test]
fn b155_b156_update_replaces_only_the_server_settings() {
    let (c, t) = live_controller();
    let (_, after, acts) = update_live(c, t, ServerSettings, settings("Renamed"));
    assert!(acts.is_empty());
    assert_eq!(after.server_settings["display_name"], "Renamed");
}

#[test]
fn b155_b156_update_replaces_only_the_keyboard_bindings() {
    let (c, t) = live_controller();
    let value = bindings(vec![binding("sidebar_show_hide", "primary+k")]);
    let (_, after, acts) = update_live(c, t, KeyboardBindings, value);
    assert!(acts.is_empty());
    assert_eq!(after.keyboard_bindings.effective[0].chord, "primary+k");
    let chord =
        effective_sidebar_toggle_chord(Some(after.keyboard_bindings.as_ref())).expect("chord");
    assert!(chord.primary && chord.key == "k");
}

#[test]
fn b155_b156_b157_update_replaces_all_provider_records_together() {
    let (c, t) = live_controller();
    let records = json!([
        record("first", "First Model"),
        record("second", "Second Model")
    ]);
    let (_, after, acts) = update_live(c, t, ProviderRecords, records);
    assert!(acts.is_empty());
    assert_eq!(after.provider_records[0]["provider_id"], "first");
    assert_eq!(after.provider_records[1]["provider_id"], "second");
    assert_eq!(
        after.provider_records[1]["models"][0]["name"],
        "Second Model"
    );
}

#[test]
fn b155_b156_update_replaces_only_the_local_agent_settings() {
    let (c, t) = live_controller();
    let value = json!([{"provider_id": "local", "enabled": false, "display_name": "Renamed Agent", "executable": "new-agent", "arguments": ["run", "--fast"], "environment_variables": []}]);
    let (_, after, acts) = update_live(c, t, LocalAgentSettings, value);
    assert!(acts.is_empty());
    let saved = &after.local_agent_settings[0];
    assert!(!saved.enabled && saved.display_name.as_deref() == Some("Renamed Agent"));
    assert_eq!(saved.executable, "new-agent");
    assert_eq!(saved.arguments, vec!["run", "--fast"]);
}

#[test]
fn b166_startup_report_arrives_as_update_part() {
    let (c, t) = live_controller();
    assert!((*view_parts(&c).startup_report).is_none());
    let (_, after, acts) = update_live(c, t, StartupReport, report());
    assert!(acts.is_empty());
    let startup = (*after.startup_report).as_ref().expect("report");
    assert_eq!(startup["start_folder_name"], "work");
    assert_eq!(startup["startup_project"], "p1");
}

#[test]
fn b159_b160_lost_connection_keeps_data_and_last_bindings_and_new_snapshot_replaces_it() {
    let now = Instant::now();
    let (c, token) = started_at(now);
    let mut snap = snapshot();
    snap.keyboard_bindings = bindings(vec![binding("sidebar_show_hide", "primary+k")]);
    let (mut c, _) = c.apply(snap_event(token, snap), now);
    let live = view_parts(&c);
    let (next, acts) = c.apply(EnvironmentEvent::ConnectionLost, now);
    c = next;
    assert!(acts.is_empty() && c.view().phase() == EnvironmentPhase::NotLive);
    assert!(Arc::ptr_eq(&live, &view_parts(&c)));
    let held = effective_sidebar_toggle_chord(c.view().keyboard_bindings()).expect("held chord");
    assert!(held.primary && held.key == "k");
    let later = now + Duration::from_secs(3600);
    let (next, acts) = c.tick(later);
    c = next;
    assert!(acts.is_empty());
    let (next, acts) = c.apply(EnvironmentEvent::Connected, later);
    c = next;
    let new_token = subscribe_token(&acts);
    assert_ne!(token, new_token);
    let (next, _) = c.apply(snap_event(new_token, fresh_snapshot()), later);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::Live);
    let fresh = view_parts(&c);
    assert_eq!(fresh.environment_profile["display_name"], "Fresh");
    assert_eq!(fresh.provider_records[0]["provider_id"], "other");
    let chord =
        effective_sidebar_toggle_chord(Some(fresh.keyboard_bindings.as_ref())).expect("chord");
    assert!(chord.primary && chord.key == "b");
}

#[test]
fn b160_late_event_of_an_old_subscription_changes_nothing() {
    let now = Instant::now();
    let (mut c, first) = live_controller();
    let (next, _) = c.apply(EnvironmentEvent::ConnectionLost, now);
    c = next;
    let (next, acts) = c.apply(EnvironmentEvent::Connected, now);
    c = next;
    let second = subscribe_token(&acts);
    let before = view_parts(&c);
    let (next, acts) = c.apply(part_event(first, ServerSettings, settings("Stale")), now);
    c = next;
    assert!(acts.is_empty() && c.view().phase() == EnvironmentPhase::NotLive);
    assert!(Arc::ptr_eq(&before, &view_parts(&c)));
    let (next, _) = c.apply(snap_event(first, snapshot()), now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::NotLive);
    let (next, _) = c.apply(snap_event(second, fresh_snapshot()), now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::Live);
    let live_before = view_parts(&c);
    let (next, acts) = c.apply(part_event(first, ServerSettings, settings("Late")), now);
    c = next;
    assert!(acts.is_empty());
    let live_after = view_parts(&c);
    assert_eq!(live_after.server_settings["display_name"], "Fresh");
    assert!(Arc::ptr_eq(&live_before, &live_after));
}

#[test]
fn b159_b160_error_closed_and_failed_retry_with_catalog_waits() {
    let mut now = Instant::now();
    let (mut c, mut token) = started_at(now);
    let waits = [250u64, 500, 1000, 2000, 4000, 8000, 16000, 30000, 30000];
    for (index, millis) in waits.into_iter().enumerate() {
        let event = match index % 3 {
            0 => EnvironmentEvent::Error(token, ErrorPayload::new(ErrorTag::InternalError, "boom")),
            1 => EnvironmentEvent::Closed(token),
            _ => EnvironmentEvent::Failed(token, ClientError::protocol("bad record")),
        };
        let (next, acts) = c.apply(event, now);
        c = next;
        assert!(acts.is_empty() && c.view().phase() == EnvironmentPhase::NotReadYet);
        let wait = Duration::from_millis(millis);
        let (next, acts) = c.tick(now + wait.saturating_sub(Duration::from_millis(1)));
        c = next;
        assert!(acts.is_empty());
        let (next, acts) = c.tick(now + wait);
        c = next;
        token = subscribe_token(&acts);
        now += wait;
    }
    let (next, _) = c.apply(snap_event(token, snapshot()), now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::Live);
    let error = EnvironmentEvent::Error(token, ErrorPayload::new(ErrorTag::InternalError, "boom"));
    let (next, _) = c.apply(error, now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::NotLive);
    let (next, acts) = c.tick(now + Duration::from_millis(249));
    c = next;
    assert!(acts.is_empty());
    let (_, acts) = c.tick(now + Duration::from_millis(250));
    assert_ne!(subscribe_token(&acts), token);
}

#[test]
fn b236_unreadable_binding_logs_action_only_and_keeps_default() {
    let now = Instant::now();
    let (mut c, token) = started_at(now);
    let mut snap = snapshot();
    snap.keyboard_bindings = bindings(vec![binding("sidebar_show_hide", "hyper+x")]);
    let (next, acts) = c.apply(snap_event(token, snap), now);
    c = next;
    let [EnvironmentAction::Log(log)] = acts.as_slice() else {
        panic!("expected one log action, got {acts:?}");
    };
    let line = log.render();
    assert!(
        line.contains("sidebar_show_hide") && !line.contains("hyper+x"),
        "log line: {line}"
    );
    let parts = view_parts(&c);
    let chord =
        effective_sidebar_toggle_chord(Some(parts.keyboard_bindings.as_ref())).expect("chord");
    assert!(chord.primary && chord.key == "b");
}

fn secret_snapshot() -> EnvironmentSnapshot {
    let mut snap = snapshot();
    snap.local_agent_settings = agent_settings(vec![
        variable("PLAIN", "plain-secret-value-447", false, false),
        variable("TOKEN", "sensitive-secret-value-447", true, true),
        variable("EMPTY", "another-sensitive-447", true, false),
    ]);
    snap.keyboard_bindings = bindings(vec![
        binding("sidebar_show_hide", "primary+b"),
        binding("sidebar_show_hide", "hyper+x"),
    ]);
    snap
}

fn find_variable<'a>(parts: &'a EnvironmentParts, name: &str) -> &'a LocalAgentVariable {
    parts
        .local_agent_settings
        .first()
        .and_then(|s| s.environment_variables.iter().find(|v| v.name == name))
        .expect("test variable")
}

fn assert_no_secret(text: &str, secret: &str) {
    assert!(!text.contains(secret), "secret leaked in: {text}");
}

fn assert_debug_hidden(name: &str, text: &str, secrets: &[&str]) {
    for secret in secrets {
        assert!(!text.contains(secret), "{name} leaked {secret}: {text}");
    }
}

#[test]
fn b162_b163_b200_sensitive_values_never_reach_view_notice_log_or_debug() {
    let now = Instant::now();
    let (mut c, token) = started_at(now);
    let (next, acts) = c.apply(snap_event(token, secret_snapshot()), now);
    c = next;
    let parts = view_parts(&c);
    let value = |name: &str| find_variable(&parts, name).value.as_deref();
    let token_variable = find_variable(&parts, "TOKEN");
    assert_eq!(value("PLAIN"), Some("plain-secret-value-447"));
    assert!(token_variable.value.is_none() && token_variable.sensitive && token_variable.redacted);
    assert!(value("EMPTY").is_none() && find_variable(&parts, "EMPTY").sensitive);
    let log_text = acts
        .iter()
        .filter_map(|a| match a {
            EnvironmentAction::Log(log) => Some(log.render()),
            EnvironmentAction::Subscribe(_) => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(log_text.contains("sidebar_show_hide") && !log_text.contains("hyper+x"));
    let state_debug = format!("{c:?}");
    let view_debug = format!("{:?}", c.view());
    for secret in [
        "plain-secret-value-447",
        "sensitive-secret-value-447",
        "another-sensitive-447",
    ] {
        assert_no_secret(&state_debug, secret);
        assert_no_secret(&view_debug, secret);
        assert_no_secret(&log_text, secret);
    }
    let settings = agent_settings(vec![
        variable("TOKEN", "update-sensitive-447", true, false),
        variable("PLAIN", "plain-update-value-447", false, false),
    ]);
    let (next, _) = c.apply(part_event(token, LocalAgentSettings, settings), now);
    c = next;
    let parts = view_parts(&c);
    let value = |name: &str| find_variable(&parts, name).value.as_deref();
    assert!(value("TOKEN").is_none());
    assert_eq!(value("PLAIN"), Some("plain-update-value-447"));
    let state_debug = format!("{c:?}");
    assert_no_secret(&state_debug, "update-sensitive-447");
    assert_no_secret(&state_debug, "plain-update-value-447");
}

#[test]
fn y1_debug_output_hides_variable_and_argument_values() {
    let now = Instant::now();
    let (mut c, token) = started_at(now);
    let secrets = ["y1-sensitive", "y1-plain", "y1-argument"];
    let mut snap = snapshot();
    snap.local_agent_settings = agent_settings_with(
        secrets[2],
        vec![
            variable("TOKEN", secrets[0], true, true),
            variable("PLAIN", secrets[1], false, false),
        ],
    );
    snap.keyboard_bindings = bindings(vec![binding("sidebar_show_hide", "hyper+x")]);
    let event = snap_event(token, snap);
    let event_debug = format!("{event:?}");
    let (next, actions) = c.apply(event, now);
    c = next;
    let action_debug = format!("{actions:?}");
    let log_text = actions
        .iter()
        .filter_map(|action| match action {
            EnvironmentAction::Log(log) => Some(log.render()),
            EnvironmentAction::Subscribe(_) => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let state_debug = format!("{c:?}");
    let notice_debug = format!("{:?}", StreamNotice::Environment(c.view().clone()));
    let update = part_event(
        token,
        LocalAgentSettings,
        agent_settings_with(
            secrets[2],
            vec![
                variable("TOKEN", secrets[0], true, false),
                variable("PLAIN", secrets[1], false, false),
            ],
        ),
    );
    let update_debug = format!("{update:?}");
    assert_debug_hidden("event", &event_debug, &secrets);
    assert_debug_hidden("update", &update_debug, &secrets);
    assert_debug_hidden("action", &action_debug, &secrets);
    assert_debug_hidden("state", &state_debug, &secrets);
    assert_debug_hidden("notice", &notice_debug, &secrets);
    assert_debug_hidden("log", &log_text, &secrets);
    assert!(log_text.contains("sidebar_show_hide"));
}

#[test]
fn y3_bad_binding_rules_keep_the_snapshot_live_and_defaults() {
    let now = Instant::now();
    let (mut c, token) = started_at(now);
    let mut snap = snapshot();
    snap.keyboard_bindings = json!({
        "effective": [
            {"action": "new_thread"},
            {"action": "stop_work", "chord": 7},
            "not-an-object"
        ]
    });
    let (next, actions) = c.apply(snap_event(token, snap), now);
    c = next;
    assert_eq!(c.view().phase(), EnvironmentPhase::Live);
    let parts = view_parts(&c);
    let chords = effective_sidebar_toggle_chords(Some(parts.keyboard_bindings.as_ref()));
    assert!(chords.is_empty());
    let new_thread =
        raktar_app::shortcuts::effective_new_thread_chords(Some(parts.keyboard_bindings.as_ref()));
    assert_eq!(new_thread.len(), 2);
    let logs: Vec<String> = actions
        .iter()
        .filter_map(|action| match action {
            EnvironmentAction::Log(log) => Some(log.render()),
            EnvironmentAction::Subscribe(_) => None,
        })
        .collect();
    assert_eq!(logs.len(), 2);
    assert!(logs.iter().any(|line| line.contains("new_thread")));
    assert!(logs.iter().any(|line| line.contains("stop_work")));
}
