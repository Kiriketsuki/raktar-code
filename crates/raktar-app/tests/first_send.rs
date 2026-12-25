mod support;

use support::composer::*;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext};
use raktar_app::composer_host::CreateThreadCall;
use raktar_app::composer_texts;
use raktar_app::environment_data::EnvironmentViewData;
use raktar_app::environment_parts::{EnvironmentParts, LocalAgentSettings};
use raktar_app::local_state::{Draft, LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT, PromotionTarget};
use raktar_app::promoting_draft_recovery::PromotingAnswer;
use raktar_app::route_view::Route;
use raktar_app::shell_runner::ShellEvent;
use raktar_app::storage::{FileStateStore, LocalStateStore};
use raktar_client::{
    ClientError, CreateThreadInput, CreateThreadReply, FailureReason, PermissionMode, WorkStyle,
};
use serde_json::{Value, json};

const DRAFT_ID: &str = "draft-1";
const SECOND_DRAFT_ID: &str = "draft-2";
const NEW_THREAD_ID: &str = "thread-old";

fn draft(id: &str, text: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: 1,
        text: text.to_string(),
        configured_provider: Some("local".to_string()),
        model: Some("model-1".to_string()),
        permission_mode: Some("unrestricted".to_string()),
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn save_drafts(dir: &TempDir, drafts: &[Draft]) {
    let mut map = BTreeMap::new();
    for item in drafts {
        map.insert(item.draft_id.clone(), item.clone());
    }
    FileStateStore::new(dir.path())
        .save_drafts(&map)
        .expect("save drafts");
}

fn send_event(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    event: ShellEvent,
    now: Duration,
) {
    with_main_view(visual, window, |view, _window, cx| {
        view.apply_shell_event(event, now, cx);
        view.poll_at(now, cx);
    });
    support::draw(visual);
}

fn open_draft(visual: &mut VisualTestContext, window: AnyWindowHandle, draft_id: &str) {
    with_main_view(visual, window, |view, window, cx| {
        view.open_route(
            Route::Draft {
                draft_id: draft_id.to_string(),
            },
            window,
            cx,
        );
    });
    support::activate(visual);
    support::draw(visual);
}

fn setup_draft(
    cx: &mut TestAppContext,
    name: &str,
    drafts: Vec<Draft>,
    open_id: &str,
) -> (TempDir, AnyWindowHandle, VisualTestContext) {
    let (dir, window, mut visual) = open_window(cx, name, move |dir| {
        save_drafts(dir, &drafts);
    });
    send_event(
        &mut visual,
        window,
        support::connected_snapshot(ENVIRONMENT_ID),
        Duration::ZERO,
    );
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_catalog_data(live_catalog(&[]), cx);
    });
    support::draw(&mut visual);
    open_draft(&mut visual, window, open_id);
    (dir, window, visual)
}

struct RecordingCreateCall {
    root: PathBuf,
    requests: Mutex<Vec<(String, CreateThreadInput)>>,
    saved_before: Mutex<Vec<bool>>,
}

impl RecordingCreateCall {
    fn new(root: &std::path::Path) -> Self {
        Self {
            root: root.to_path_buf(),
            requests: Mutex::new(Vec::new()),
            saved_before: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<(String, CreateThreadInput)> {
        self.requests.lock().expect("requests lock").clone()
    }

    fn saved_before(&self) -> Vec<bool> {
        self.saved_before.lock().expect("saved lock").clone()
    }
}

impl CreateThreadCall for RecordingCreateCall {
    fn start_create_thread(&self, command_id: String, input: CreateThreadInput) {
        let thread_id = input.thread_id.clone();
        let message_id = input
            .first_message
            .as_ref()
            .and_then(|message| message.message_id.clone());
        let saved = FileStateStore::new(&self.root)
            .load_state()
            .drafts
            .values()
            .any(|draft| {
                draft
                    .promotion_target
                    .as_ref()
                    .is_some_and(|target| Some(&target.thread_id) == thread_id.as_ref())
                    && draft.first_message_id == message_id
            });
        self.saved_before.lock().expect("saved lock").push(saved);
        self.requests
            .lock()
            .expect("requests lock")
            .push((command_id, input));
    }
}

fn wait_create_calls(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    call: &Arc<RecordingCreateCall>,
    count: usize,
) -> Vec<(String, CreateThreadInput)> {
    let call_for_wait = Arc::clone(call);
    let ready = wait_for(|| {
        with_main_view(visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
        });
        call_for_wait.requests().len() >= count
    });
    assert!(ready, "create thread call arrives");
    call.requests()
}

fn message_item(thread_id: &str, message_id: &str, text: &str) -> Value {
    json!({
        "item_id": message_id,
        "thread_id": thread_id,
        "run_id": "r1",
        "ordinal": 1,
        "type": "message",
        "status": "completed",
        "body": {"role": "user", "maker": "user", "text": text,
                 "created_at": "2026-12-23T18:00:00Z"},
        "updated_at": "2026-12-23T18:00:00Z"
    })
}

fn reply_for(input: &CreateThreadInput, text: &str) -> CreateThreadReply {
    let thread_id = input.thread_id.clone().expect("thread id");
    let message_id = input
        .first_message
        .as_ref()
        .and_then(|message| message.message_id.clone())
        .expect("message id");
    CreateThreadReply {
        cursor: 1,
        thread_id: thread_id.clone(),
        projection: json!({
            "thread": {"thread_id": thread_id, "title": "hello 世界"},
            "runs": [{"run_id": "r1", "status": "running"}],
            "items": [message_item(&thread_id, &message_id, text)]
        }),
        repeat: false,
    }
}

#[gpui::test]
fn a2_b28_b29_b31_s1_first_send_sends_fields_and_keeps_new_text(cx: &mut TestAppContext) {
    let (_dir, window, mut visual, call, _command_id, input) = start_first_send(cx, "first-send");
    assert_first_send_input(&input);
    assert!(
        call.saved_before()[0],
        "draft is on disk before the command"
    );
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("ab"));
    assert!(matches!(
        with_main_view(&mut visual, window, |view, _window, _cx| {
            view.draft_send_state(DRAFT_ID)
        }),
        raktar_app::send_machine::SendState::Sent(_)
    ));
    let message_id = input
        .first_message
        .as_ref()
        .and_then(|message| message.message_id.clone())
        .expect("message id");
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.timeline_early_message_id(cx)
        })
        .as_deref(),
        Some(message_id.as_str())
    );
    assert!(
        visual
            .debug_bounds(raktar_app::draft_view::DRAFT_VIEW_ID)
            .is_some()
    );
    assert!(
        visual
            .debug_bounds(raktar_app::draft_view::DRAFT_HEADING_ID)
            .is_none()
    );
}

#[gpui::test]
fn a2_b30_b31_first_send_accepted_moves_route_and_removes_draft(cx: &mut TestAppContext) {
    let (dir, window, mut visual, _call, command_id, input) = start_first_send(cx, "first-route");
    let reply = reply_for(&input, "hello  世界");
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&command_id, Ok(reply), cx);
    });
    support::draw(&mut visual);
    assert_first_send_accepted(&mut visual, window, &input, dir.path());
}

fn start_first_send(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    TempDir,
    AnyWindowHandle,
    VisualTestContext,
    Arc<RecordingCreateCall>,
    String,
    CreateThreadInput,
) {
    let (dir, window, mut visual) =
        setup_draft(cx, name, vec![draft(DRAFT_ID, "  hello  世界  ")], DRAFT_ID);
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::press(&mut visual, "enter");
    visual.simulate_input("ab");
    support::draw(&mut visual);
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    let (command_id, input) = requests[0].clone();
    (dir, window, visual, call, command_id, input)
}

fn assert_first_send_input(input: &CreateThreadInput) {
    assert_eq!(input.project_id, PROJECT_ID);
    assert_eq!(input.title, "hello 世界");
    assert_eq!(input.provider_id, "local");
    assert_eq!(input.model, "model-1");
    assert_eq!(input.permission_mode, PermissionMode::Unrestricted);
    assert_eq!(input.work_style, WorkStyle::NormalWork);
    let message = input.first_message.as_ref().expect("first message");
    assert_eq!(message.text, "hello  世界");
    assert!(
        message
            .message_id
            .as_deref()
            .is_some_and(|id| id.starts_with("message-"))
    );
    assert!(
        input
            .thread_id
            .as_deref()
            .is_some_and(|id| id.starts_with("thread-"))
    );
}

fn assert_first_send_accepted(
    visual: &mut VisualTestContext,
    window: AnyWindowHandle,
    input: &CreateThreadInput,
    root: &std::path::Path,
) {
    let thread_id = input.thread_id.clone().expect("thread id");
    assert_eq!(
        with_main_view(visual, window, |view, _window, _cx| view.route().clone()),
        Route::Thread {
            environment_id: ENVIRONMENT_ID.to_string(),
            thread_id,
        }
    );
    assert_eq!(composer_text(visual, window).as_deref(), Some("ab"));
    assert!(composer_focused(visual, window));
    assert_eq!(
        with_main_view(visual, window, |view, _window, cx| {
            view.timeline_early_message_id(cx)
        }),
        None
    );
    assert!(wait_for(|| {
        settle_poll(visual, window);
        !FileStateStore::new(root)
            .load_state()
            .drafts
            .contains_key(DRAFT_ID)
    }));
}

#[gpui::test]
fn b87_first_send_after_failure_uses_new_ids(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = setup_draft(
        cx,
        "first-retry-new-ids",
        vec![draft(DRAFT_ID, "try")],
        DRAFT_ID,
    );
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::press(&mut visual, "enter");
    let first = wait_create_calls(&mut visual, window, &call, 1);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&first[0].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    support::press(&mut visual, "enter");
    let second = wait_create_calls(&mut visual, window, &call, 2);
    assert_ne!(second[1].0, first[0].0);
    assert_ne!(second[1].1.thread_id, first[0].1.thread_id);
    let first_message = first[0]
        .1
        .first_message
        .as_ref()
        .and_then(|m| m.message_id.clone());
    let second_message = second[1]
        .1
        .first_message
        .as_ref()
        .and_then(|m| m.message_id.clone());
    assert_ne!(second_message, first_message);
}

#[gpui::test]
fn b32_e7_a2_failed_first_send_brings_draft_text_and_place_back(cx: &mut TestAppContext) {
    let (dir, window, mut visual) =
        setup_draft(cx, "first-fail", vec![draft(DRAFT_ID, "first")], DRAFT_ID);
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::press(&mut visual, "enter");
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some(""));
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&requests[0].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| view
            .route()
            .clone()),
        Route::Draft {
            draft_id: DRAFT_ID.to_string()
        }
    );
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("first"));
    assert!(
        visual
            .debug_bounds(raktar_app::draft_view::DRAFT_HEADING_ID)
            .is_some()
    );
    let restored = wait_for(|| {
        settle_poll(&mut visual, window);
        let stored = FileStateStore::new(dir.path()).load_state();
        stored
            .drafts
            .get(DRAFT_ID)
            .is_some_and(|draft| draft.promotion_target.is_none() && draft.text == "first")
    });
    assert!(restored, "draft returns to Saved");
}

#[gpui::test]
fn b66_a35_first_send_takes_row_away_and_failed_send_brings_it_back(cx: &mut TestAppContext) {
    let (dir, window, mut visual) =
        setup_draft(cx, "first-row", vec![draft(DRAFT_ID, "first")], DRAFT_ID);
    assert!(support::a11y_tree(&mut visual).contains("Draft, first, Harbor Notes"));
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(!support::a11y_tree(&mut visual).contains("Draft, first, Harbor Notes"));
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&requests[0].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    assert!(support::a11y_tree(&mut visual).contains("Draft, first, Harbor Notes"));
}

#[gpui::test]
fn b25_b32_first_send_failure_with_filled_composer_offers_copy(cx: &mut TestAppContext) {
    let (dir, window, mut visual) =
        setup_draft(cx, "first-copy", vec![draft(DRAFT_ID, "first")], DRAFT_ID);
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::press(&mut visual, "enter");
    visual.simulate_input("new");
    support::draw(&mut visual);
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&requests[0].0, Err(ClientError::runtime("refused")), cx);
    });
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("new"));
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(composer_texts::COPY_MESSAGE_ARIA_LABEL));
    let copy = visual.debug_bounds("notice-copy-0").expect("copy control");
    visual.simulate_click(copy.center(), gpui::Modifiers::none());
    support::draw(&mut visual);
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("first".to_string())
    );
}

#[gpui::test]
fn s1_first_send_keeps_text_typed_during_failed_save(cx: &mut TestAppContext) {
    let (dir, window, mut visual) = setup_draft(
        cx,
        "first-save-fail",
        vec![draft(DRAFT_ID, "first")],
        DRAFT_ID,
    );
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    std::fs::create_dir_all(dir.path().join("drafts.json.tmp")).expect("block draft temp");
    support::press(&mut visual, "enter");
    visual.simulate_input("ab");
    support::draw(&mut visual);
    let done = wait_for(|| {
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.poll_at(Duration::from_secs(1), cx);
            view.composer_machine_count() == 0
        })
    });
    assert!(done, "save failure ends the machine");
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("ab"));
    assert!(call.requests().is_empty());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains("could not be saved"));
    assert!(tree.contains(composer_texts::COPY_MESSAGE_ARIA_LABEL));
    let state = FileStateStore::new(dir.path()).load_state();
    assert!(state.drafts.contains_key(DRAFT_ID));
}

fn provider_environment(status: &str) -> EnvironmentViewData {
    let parts = EnvironmentParts {
        environment_profile: Arc::new(json!({})),
        server_settings: Arc::new(json!({})),
        keyboard_bindings: Arc::new(Default::default()),
        provider_records: Arc::new(json!([{
            "provider_id": "local",
            "status": status,
            "found": true,
            "sign_in_status": "unknown",
            "checked_at": "t",
            "models": [{"id": "model-1", "name": "model-1", "default_flag": true}]
        }])),
        local_agent_settings: Arc::new(vec![LocalAgentSettings {
            provider_id: "local".to_string(),
            enabled: true,
            display_name: None,
            executable: String::new(),
            arguments: Vec::new(),
            environment_variables: Vec::new(),
        }]),
        startup_report: Arc::new(None),
    };
    EnvironmentViewData::Live(Arc::new(parts))
}

#[gpui::test]
fn b10_b84_a22_error_agent_sends_only_with_a_draft_model_choice(cx: &mut TestAppContext) {
    let mut no_model = draft(DRAFT_ID, "try");
    no_model.configured_provider = None;
    no_model.model = None;
    let mut with_model = draft(SECOND_DRAFT_ID, "try");
    with_model.configured_provider = None;
    let (dir, window, mut visual) =
        setup_draft(cx, "first-provider", vec![no_model, with_model], DRAFT_ID);
    send_event(
        &mut visual,
        window,
        ShellEvent::Environment(provider_environment("error")),
        Duration::ZERO,
    );
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    assert!(visual.debug_bounds("composer-send").is_some());
    let tree = support::a11y_tree(&mut visual);
    assert!(tree.contains(composer_texts::SEND_DISABLED_PROVIDER));
    support::press(&mut visual, "enter");
    support::draw(&mut visual);
    assert!(call.requests().is_empty());
    open_draft(&mut visual, window, SECOND_DRAFT_ID);
    support::press(&mut visual, "enter");
    let requests = wait_create_calls(&mut visual, window, &call, 1);
    assert_eq!(requests[0].1.provider_id, "local");
    assert_eq!(requests[0].1.model, "model-1");
}

#[gpui::test]
fn b32_b62_e19_first_send_retries_same_id_twice_then_restores(cx: &mut TestAppContext) {
    let (dir, window, mut visual) =
        setup_draft(cx, "first-retry", vec![draft(DRAFT_ID, "retry")], DRAFT_ID);
    let call = Arc::new(RecordingCreateCall::new(dir.path()));
    with_main_view(&mut visual, window, |view, _window, _cx| {
        view.set_create_thread_call(call.clone());
    });
    support::press(&mut visual, "enter");
    let first = wait_create_calls(&mut visual, window, &call, 1);
    let error = ClientError::transport(FailureReason::ConnectionBreak, "connection break");
    for expected in [2_usize, 3] {
        with_main_view(&mut visual, window, |view, _window, cx| {
            view.apply_create_thread_result(&first[0].0, Err(error.clone()), cx);
        });
        support::draw(&mut visual);
        let requests = call.requests();
        assert_eq!(requests.len(), expected);
        assert_eq!(requests[expected - 1].0, first[0].0);
        assert_eq!(
            requests[expected - 1].1.first_message,
            first[0].1.first_message
        );
        assert_eq!(requests[expected - 1].1.thread_id, first[0].1.thread_id);
    }
    with_main_view(&mut visual, window, |view, _window, cx| {
        view.apply_create_thread_result(&first[0].0, Err(error), cx);
    });
    support::draw(&mut visual);
    assert_eq!(composer_text(&mut visual, window).as_deref(), Some("retry"));
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .get(DRAFT_ID)
            .is_some_and(|draft| draft.promotion_target.is_none() && draft.text == "retry")
    });
    assert!(saved, "draft returns to Saved after the repeats");
}

fn promoting_draft() -> Draft {
    let mut item = draft(DRAFT_ID, "saved");
    item.promotion_target = Some(PromotionTarget {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: NEW_THREAD_ID.to_string(),
    });
    item.first_message_id = Some("message-old".to_string());
    item
}

#[gpui::test]
fn b168_restart_promoting_draft_restores_on_unknown_and_removes_on_message(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) =
        setup_draft(cx, "restart-restore", vec![promoting_draft()], DRAFT_ID);
    let route = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    });
    send_event(
        &mut visual,
        window,
        ShellEvent::ThreadLookup {
            environment_id: Some(ENVIRONMENT_ID.to_string()),
            thread_id: NEW_THREAD_ID.to_string(),
            answer: PromotingAnswer::UnknownThread,
        },
        Duration::ZERO,
    );
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| view
            .route()
            .clone()),
        route
    );
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .get(DRAFT_ID)
            .is_some_and(|draft| draft.promotion_target.is_none() && draft.text == "saved")
    });
    assert!(saved);
}

#[gpui::test]
fn b168_restart_promoting_draft_removes_when_thread_has_message(cx: &mut TestAppContext) {
    let (dir, window, mut visual) =
        setup_draft(cx, "restart-complete", vec![promoting_draft()], DRAFT_ID);
    let route = with_main_view(&mut visual, window, |view, _window, _cx| {
        view.route().clone()
    });
    send_event(
        &mut visual,
        window,
        ShellEvent::ThreadLookup {
            environment_id: Some(ENVIRONMENT_ID.to_string()),
            thread_id: NEW_THREAD_ID.to_string(),
            answer: PromotingAnswer::HasMessageOrRun,
        },
        Duration::ZERO,
    );
    assert_eq!(
        with_main_view(&mut visual, window, |view, _window, _cx| view
            .route()
            .clone()),
        route
    );
    let removed = wait_for(|| {
        settle_poll(&mut visual, window);
        !FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .contains_key(DRAFT_ID)
    });
    assert!(removed);
}

#[gpui::test]
fn a12_e12_persistent_draft_save_failure_shows_notice_and_saves_when_disk_frees(
    cx: &mut TestAppContext,
) {
    let (dir, window, mut visual) = setup_draft(
        cx,
        "draft-save-retry-limit",
        vec![draft(DRAFT_ID, "first")],
        DRAFT_ID,
    );
    let blocker = dir.path().join("drafts.json.tmp");
    std::fs::create_dir_all(&blocker).expect("block draft temp");
    visual.simulate_input("!");
    support::draw(&mut visual);
    let expected = composer_text(&mut visual, window).expect("composer text");
    assert!(expected.contains("first") && expected.contains('!'));
    let noticed = wait_for(|| {
        settle_poll(&mut visual, window);
        support::a11y_tree(&mut visual).contains(LOCAL_STATE_WRITE_FAILED_NOTICE_TEXT)
    });
    assert!(noticed, "save failure notice appears");
    assert_eq!(
        composer_text(&mut visual, window).as_deref(),
        Some(expected.as_str())
    );
    std::fs::remove_dir(&blocker).expect("free draft temp");
    let saved = wait_for(|| {
        settle_poll(&mut visual, window);
        FileStateStore::new(dir.path())
            .load_state()
            .drafts
            .get(DRAFT_ID)
            .is_some_and(|item| item.text == expected)
    });
    assert!(saved, "slow retry saves draft after disk frees");
}
