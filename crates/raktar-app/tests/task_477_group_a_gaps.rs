//! Group A gap screen integration tests for task 477 (A1, A2, A4).

mod support;

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AnyWindowHandle, Modifiers, TestAppContext, VisualTestContext};
use raktar_app::approval_card::{ApprovalAnswerCall, ApprovalAnswerPort};
use raktar_app::approval_texts::{
    APPROVAL_CONNECTION_NOT_READY_REASON, APPROVAL_STATUS_COMPLETED, answer_error_text,
};
use raktar_app::home_view::HOME_ADD_CONTROL_ID;
use raktar_app::main_window::{AppRuntime, install_quit_observer, open_main_window};
use raktar_app::providers_texts as ptexts;
use raktar_app::route_view::{CatalogData, Route, ThreadData};
use raktar_app::shell_runner::{ShellEvent, ShellHandle};
use raktar_client::{ApprovalDecision, CatalogPhase};
use serde_json::{Map, Value, json};
use support::composer::{
    THREAD_ID as CMP_THREAD, TempDir, connected_snapshot, open_window, reconnecting_snapshot,
    setup_thread, with_main_view,
};

const DRAW_PASSES: usize = 3;
const SAMPLE_TIME: &str = "2026-12-23T18:00:00Z";
const TURN_CONTINUED: &str = "Turn continued after approval";
const APPROVED_CURSOR: i64 = 2;
const SECOND_REV: u64 = 2;
const APPROVE_R1: &str = "timeline-approval-approve-r1";
const DECLINE_R1: &str = "timeline-approval-decline-r1";
const DONE_R1: &str = "timeline-approval-done-r1";
const ERROR_R1: &str = "timeline-approval-error-r1";
const ROW_A1: &str = "timeline-row-a1";
const ENV_NAME: &str = "Local";
const PROBLEM_TEXT: &str = "The server rejected the stored settings, so default settings apply.";
const PROV_HIDDEN: [&str; 5] = [
    "providers-settings-reset-banner",
    "providers-settings-reset-button",
    "providers-enabled",
    "providers-check",
    "providers-add-variable",
];
const BANNED_ROLES: [&str; 5] = ["TextInput", "MenuItem", "ComboBox", "ListBox", "Tab"];
const CHROME_BTNS: [&str; 6] = [
    "window-minimize",
    "window-maximize",
    "window-close",
    raktar_app::sidebar_view::SIDEBAR_TOGGLE_ID,
    raktar_app::sidebar_view::SIDEBAR_SETTINGS_ID,
    HOME_ADD_CONTROL_ID,
];

struct RecordingPort(Rc<RefCell<Vec<ApprovalAnswerCall>>>);
impl ApprovalAnswerPort for RecordingPort {
    fn start_answer(&mut self, call: ApprovalAnswerCall) -> Result<(), String> {
        self.0.borrow_mut().push(call);
        Ok(())
    }
}

fn draw(v: &mut VisualTestContext) {
    (0..DRAW_PASSES).for_each(|_| support::draw(v));
}

fn visible(v: &mut VisualTestContext, sel: &'static str) {
    let b = v
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("missing {sel}"));
    assert!(b.size.width.as_f32() > 0.0 && b.size.height.as_f32() > 0.0);
}

fn click(v: &mut VisualTestContext, sel: &'static str) {
    let b = v
        .debug_bounds(sel)
        .unwrap_or_else(|| panic!("missing {sel}"));
    v.simulate_click(b.center(), Modifiers::none());
    draw(v);
}

fn deliver(v: &mut VisualTestContext, w: AnyWindowHandle, ev: ShellEvent) {
    with_main_view(v, w, |m, _, cx| {
        m.apply_shell_event(ev, Duration::ZERO, cx);
        m.poll_at(Duration::ZERO, cx);
    });
    draw(v);
}

fn aria<'a>(n: &'a Value, k: &str) -> Option<&'a str> {
    n.get("aria")?.get(k)?.as_str()
}

fn open_app(
    cx: &mut TestAppContext,
    sh: Option<ShellHandle>,
    dir: &Path,
    t0: Instant,
) -> (AnyWindowHandle, VisualTestContext) {
    let p = raktar_app::window_placement::initial_placement(None, None, None, &[]);
    cx.update(|a| {
        a.set_global(raktar_app::preferences::DevicePreferences::defaults());
        a.set_global(raktar_app::theme::Theme::light());
        let rt = AppRuntime::new(
            sh,
            raktar_app::window_placement::PlacementTracker::new(p),
            Some(raktar_app::storage::FileStateStore::new(dir)),
            t0,
        );
        a.set_global(rt);
        install_quit_observer(a);
        open_main_window(a);
    });
    cx.run_until_parked();
    let w = cx.windows()[0];
    let mut v = VisualTestContext::from_window(w, cx);
    support::activate(&mut v);
    (w, v)
}

fn approval_proj(ok: bool) -> Value {
    let (ist, pending) = if ok {
        ("completed", json!([]))
    } else {
        (
            "waiting",
            json!([{"request_id":"r1","kind":"command","state":"pending","answer_state":"live","created_at":SAMPLE_TIME}]),
        )
    };
    let mut items = vec![
        json!({"item_id":"request:r1","thread_id":CMP_THREAD,"run_id":"run-1","ordinal":1,"type":"approval_request","status":ist,"body":{"request_id":"r1","kind":"command","detail":"cargo test","reason":null,"paths_unknown":false,"started_at":SAMPLE_TIME},"updated_at":SAMPLE_TIME}),
    ];
    if ok {
        items[0]["body"]["decision"] = json!("approved");
        items.push(json!({"item_id":"a1","thread_id":CMP_THREAD,"run_id":"run-1","ordinal":2,"type":"message","status":"completed","body":{"role":"assistant","maker":"assistant","text":TURN_CONTINUED,"created_at":SAMPLE_TIME},"updated_at":SAMPLE_TIME}));
    }
    json!({"thread":{"thread_id":CMP_THREAD,"title":"Release plan"},"runs":[{"run_id":"run-1","status":"running"}],"pending_requests":pending,"items":items})
}

fn finish_turn(v: &mut VisualTestContext, w: AnyWindowHandle, command_id: String) {
    let result = Ok(raktar_client::AnswerApprovalRequestReply {
        cursor: APPROVED_CURSOR,
    });
    let data = ThreadData {
        revision: SECOND_REV,
        ..support::composer::thread_data(CMP_THREAD, approval_proj(true))
    };
    with_main_view(v, w, |m, _, cx| {
        m.apply_shell_event(
            ShellEvent::ApprovalAnswer { command_id, result },
            Duration::ZERO,
            cx,
        );
        m.apply_thread_data(Some(data), cx);
    });
    draw(v);
}

// Answer a question. Approve after reconnect and finish the turn on screen. 12 A19.
#[gpui::test]
fn spec12_a19_approve_after_reconnect_completes_turn_on_screen(cx: &mut TestAppContext) {
    let (_d, w, mut v) = open_window(cx, "a19-complete-turn", |_| {});
    setup_thread(&mut v, w, approval_proj(false));
    let calls = Rc::new(RefCell::new(Vec::new()));
    with_main_view(&mut v, w, |m, _, cx| {
        m.set_timeline_answer_port(Box::new(RecordingPort(Rc::clone(&calls))), cx)
    });
    deliver(&mut v, w, reconnecting_snapshot());
    click(&mut v, APPROVE_R1);
    assert_eq!(calls.borrow().len(), 0);
    visible(&mut v, ERROR_R1);
    let err = answer_error_text(APPROVAL_CONNECTION_NOT_READY_REASON);
    assert!(support::a11y_tree(&mut v).contains(&err));
    deliver(&mut v, w, connected_snapshot());
    click(&mut v, APPROVE_R1);
    let cid = {
        let r = calls.borrow();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].input.request_id, "r1");
        assert_eq!(r[0].input.decision, ApprovalDecision::Approve);
        r[0].command_id.clone()
    };
    assert!(v.debug_bounds(ERROR_R1).is_none());
    finish_turn(&mut v, w, cid);
    for sel in [APPROVE_R1, DECLINE_R1, ERROR_R1] {
        assert!(v.debug_bounds(sel).is_none());
    }
    visible(&mut v, DONE_R1);
    visible(&mut v, ROW_A1);
    let tree = support::a11y_tree(&mut v);
    assert!(tree.contains(APPROVAL_STATUS_COMPLETED) && tree.contains(TURN_CONTINUED));
}

fn rejected_env() -> raktar_app::environment_data::EnvironmentViewData {
    let ss = json!({"display_name":"","problem":{"kind":raktar_wire::SETTINGS_FILE_REJECTED,"message":PROBLEM_TEXT}});
    let agent = raktar_app::environment_parts::LocalAgentSettings {
        provider_id: raktar_app::providers_form_model::DEFAULT_PROVIDER_ID.to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: "/bin/agent".to_string(),
        arguments: Vec::new(),
        environment_variables: Vec::new(),
    };
    let parts = raktar_app::environment_parts::EnvironmentParts {
        environment_profile: Arc::new(json!({"display_name": ENV_NAME})),
        server_settings: Arc::new(ss),
        provider_records: Arc::new(json!([])),
        keyboard_bindings: Arc::new(raktar_app::environment_bindings::KeyboardBindings::default()),
        local_agent_settings: Arc::new(vec![agent]),
        startup_report: Arc::new(None),
    };
    raktar_app::environment_data::EnvironmentViewData::Live(Arc::new(parts))
}

// Set up the agent. Disconnected rejected providers page shows only the connection note. 15 A70, B212.
#[gpui::test]
fn spec15_a70_b212_disconnected_rejected_providers_shows_only_connection_note(
    cx: &mut TestAppContext,
) {
    let (_d, w, mut v) = open_window(cx, "a70-b212-rejected", |_| {});
    with_main_view(&mut v, w, |m, win, cx| {
        m.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        m.apply_catalog_data(CatalogData::default(), cx);
        m.welcome_start_without_agent(cx);
        m.apply_environment_data(rejected_env(), cx);
        m.apply_shell_event(reconnecting_snapshot(), Duration::ZERO, cx);
        m.open_settings(
            Some(raktar_app::settings_model::SettingsPageId::Providers),
            win,
            cx,
        );
        m.poll_at(Duration::ZERO, cx);
    });
    draw(&mut v);
    let (note, down) = (
        ptexts::not_connected_note(ENV_NAME),
        support::a11y_tree(&mut v),
    );
    assert!(down.contains(&note));
    for sel in PROV_HIDDEN {
        assert!(v.debug_bounds(sel).is_none(), "{sel} online");
    }
    for t in [
        ptexts::DISPLAY_NAME_LABEL,
        ptexts::EXECUTABLE_LABEL,
        ptexts::RECORD_HEADING,
    ] {
        assert!(!down.contains(t), "form text {t:?} offline");
    }
    with_main_view(&mut v, w, |m, _, cx| {
        m.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        m.apply_environment_data(rejected_env(), cx);
        m.poll_at(Duration::ZERO, cx);
    });
    draw(&mut v);
    assert!(!support::a11y_tree(&mut v).contains(&note));
    for sel in [PROV_HIDDEN[0], PROV_HIDDEN[1], PROV_HIDDEN[2]] {
        visible(&mut v, sel);
    }
}

fn subtree(nodes: &Map<String, Value>, root: &str) -> HashSet<String> {
    let (mut seen, mut st) = (HashSet::new(), vec![root.to_string()]);
    while let Some(id) = st.pop() {
        if seen.insert(id.clone())
            && let Some(ch) = nodes
                .get(&id)
                .and_then(|n| n.get("children"))
                .and_then(Value::as_array)
        {
            st.extend(ch.iter().filter_map(Value::as_str).map(str::to_string));
        }
    }
    seen
}

fn has_text(val: &Value, needle: &str) -> bool {
    match val {
        Value::String(s) => s.contains(needle),
        Value::Array(xs) => xs.iter().any(|x| has_text(x, needle)),
        Value::Object(m) => m.values().any(|x| has_text(x, needle)),
        _ => false,
    }
}

fn assert_home_tree(v: &mut VisualTestContext) {
    let root: Value = serde_json::from_str(&support::a11y_tree(v)).expect("parse a11y json");
    let nodes = root["nodes"].as_object().expect("nodes map");
    let disabled = raktar_app::shared_texts::DISABLED_DESCRIPTION;
    let new_thread_id = raktar_app::thread_list_view::SIDEBAR_NEW_THREAD_ID;
    let new_thread_text = raktar_app::texts::DRAFT_NEW_THREAD_TEXT;
    let (mut saw_add, mut allowed_nt) = (false, HashSet::new());
    for (nid, n) in nodes {
        let role = aria(n, "role");
        assert!(role.is_none_or(|r| !BANNED_ROLES.contains(&r)));
        if role != Some("Button") {
            continue;
        }
        let id = n["element_id"]
            .as_str()
            .map(support::normalize_element_id)
            .unwrap_or("");
        if id == HOME_ADD_CONTROL_ID {
            saw_add = true;
            assert_eq!(aria(n, "label"), Some(raktar_app::texts::ADD_PROJECT_LABEL));
        } else if id == new_thread_id {
            assert!(aria(n, "description").unwrap_or("").contains(disabled));
            allowed_nt.extend(subtree(nodes, nid));
        } else {
            assert!(CHROME_BTNS.contains(&id), "extra button {id:?}");
        }
    }
    assert!(saw_add, "missing home-add-project");
    for (nid, n) in nodes {
        assert!(!has_text(n, "Send"), "Send in {nid}");
        assert!(
            allowed_nt.contains(nid) || !has_text(n, new_thread_text),
            "New thread in {nid}"
        );
    }
}

// Start the app. Empty home shows only add project and no thread action. 08 A23, B44.
#[gpui::test]
fn spec08_a23_b44_empty_home_shows_only_add_project_and_no_thread_actions(cx: &mut TestAppContext) {
    let dir = TempDir::new("a23-b44-empty-home");
    let (w, mut v) = open_app(cx, None, dir.path(), Instant::now());
    let empty = CatalogData {
        phase: CatalogPhase::Live,
        ..Default::default()
    };
    with_main_view(&mut v, w, |m, _, cx| {
        m.welcome_start_without_agent(cx);
        m.apply_shell_event(connected_snapshot(), Duration::ZERO, cx);
        m.apply_catalog_data(empty, cx);
        m.poll_at(Duration::ZERO, cx);
    });
    draw(&mut v);
    let r = with_main_view(&mut v, w, |m, _, _| m.route_view().route().clone());
    assert_eq!(r, Route::Home);
    visible(&mut v, HOME_ADD_CONTROL_ID);
    let gone = [
        raktar_app::draft_view::DRAFT_VIEW_ID,
        raktar_app::draft_view::DRAFT_COMPOSER_ID,
        raktar_app::home_view::HOME_RETRY_CONTROL_ID,
        "composer-send",
    ];
    for sel in gone {
        assert!(v.debug_bounds(sel).is_none(), "{sel} visible");
    }
    assert_home_tree(&mut v);
}
