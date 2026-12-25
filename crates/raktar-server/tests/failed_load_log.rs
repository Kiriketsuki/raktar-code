mod common;
mod provider_worker_support;
mod turn_support;

use std::io;
use std::sync::{Mutex, OnceLock};

use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, save_agent, simple_turn, start_rig,
    stop_rig, turn_request,
};
use raktar_core::{
    ACTIVITY_ITEM_TYPE_NOTICE, CONVERSATION_LOST_NOTICE_TEXT, DeliveryChoice,
    THREAD_STATUS_COMPLETED,
};
use raktar_messages::{PermissionMode, WorkStyle, to_text};
use raktar_server::provider_worker::ProviderTurnStatus;
use raktar_server::thread_parts::ThreadProjection;
use tracing_subscriber::fmt::MakeWriter;

const A82_PROJECT_ID: &str = "project-a82";
const A82_THREAD_ID: &str = "thread-a82";
const A82_RARE_WORD: &str = "RARE_LOAD_WORD_527";
const A82_USER: &str = "alice";
const A82_PASSWORD: &str = "url-load-secret-527";
const A82_QUERY_TOKEN: &str = "t527";
const A82_FRAGMENT: &str = "#frag";
const A82_QUOTED: &str = "quoted person message 527";
const A82_URL_HOST: &str = "example.test";
const LOAD_FAILED_EVENT: &str = "provider_worker_conversation_load_failed";
const LOAD_FAILED_FIXED_TEXT: &str = "agent rejected the request";
const B212_RARE_MARKER: &str = "UNIQUE_LOAD_ERR_MARKER_503";
const A82_FORBIDDEN_PARTS: [&str; 7] = [
    A82_RARE_WORD,
    A82_URL_HOST,
    A82_USER,
    A82_PASSWORD,
    A82_QUERY_TOKEN,
    A82_FRAGMENT,
    A82_QUOTED,
];

static CAPTURED_LOGS: Mutex<String> = Mutex::new(String::new());

#[derive(Clone, Copy)]
struct CaptureWriter;

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(bytes);
        match CAPTURED_LOGS.lock() {
            Ok(mut logs) => logs.push_str(&text),
            Err(poisoned) => poisoned.into_inner().push_str(&text),
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn install_log_capture() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        let subscriber = tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(false)
            .with_span_list(false)
            .with_target(false)
            .with_ansi(false)
            .with_writer(CaptureWriter)
            .finish();
        tracing::subscriber::set_global_default(subscriber)
            .expect("the log capture subscriber must install");
    });
}

fn captured_logs() -> String {
    match CAPTURED_LOGS.lock() {
        Ok(logs) => logs.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn b212_failed_load_log_writes_fixed_words_and_no_agent_text() {
    install_log_capture();
    let rig = start_rig("provider-load-log-503", fast_config()).await;
    let binary = fake_agent_path();
    save_agent(
        &rig,
        "cmd-load-log-first",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--session-id",
                "old-session",
            ]),
        ),
    )
    .await;
    let request = turn_request(
        "thread-load-log-503",
        &rig.workspace,
        PermissionMode::AskFirst,
        WorkStyle::Normal,
    );
    let (status, error, _) = simple_turn(&rig, request.clone()).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    let worker_id = rig.workers.snapshot().workers[0].id.clone();
    assert!(rig.workers.close_worker(&worker_id).await);
    let secret = "bearer-load-log-secret-503";
    let quoted = "person message load log 503";
    let raw = format!("{B212_RARE_MARKER}\nBearer {secret} \"{quoted}\"");
    save_agent(
        &rig,
        "cmd-load-log-fail",
        agent_settings(
            &binary,
            &args(&[
                "--turn-script",
                "end-turn",
                "--load-session",
                "--fail-load",
                "--load-error-message",
                raw.as_str(),
                "--session-id",
                "new-session",
            ]),
        ),
    )
    .await;
    let (status, error, _) = simple_turn(&rig, request).await;
    assert_eq!(status, ProviderTurnStatus::Completed);
    assert!(error.is_none());
    assert_b212_logs(secret, quoted);
    stop_rig(rig).await;
}

fn assert_b212_logs(secret: &str, quoted: &str) {
    let logs = captured_logs();
    let load_lines: Vec<&str> = logs
        .lines()
        .filter(|line| line.contains(LOAD_FAILED_EVENT))
        .collect();
    assert!(
        !load_lines.is_empty(),
        "the log capture holds no load failure line: {logs}"
    );
    assert!(
        load_lines
            .iter()
            .any(|line| line.contains(LOAD_FAILED_FIXED_TEXT)),
        "load log missing fixed error words: {load_lines:?}"
    );
    for forbidden in [B212_RARE_MARKER, secret, quoted] {
        assert!(!logs.contains(forbidden), "log holds {forbidden}: {logs}");
    }
}

// Spec 05 A82, B210, B212.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a82_b212_failed_load_url_password_and_quote_stay_out_of_log_and_timeline() {
    install_log_capture();
    let rig = start_rig("provider-load-log-a82", fast_config()).await;
    let first_args = args(&[
        "--turn-script",
        "end-turn",
        "--load-session",
        "--session-id",
        "old-session",
    ]);
    save_agent(
        &rig,
        "cmd-load-log-a82-first",
        agent_settings(&fake_agent_path(), &first_args),
    )
    .await;
    turn_support::seed_ready(&rig, A82_PROJECT_ID, A82_THREAD_ID).await;
    send_a82_turn(&rig, "cmd-send-1", "message-1", "First message").await;
    let worker_id = rig.workers.snapshot().workers[0].id.clone();
    assert!(rig.workers.close_worker(&worker_id).await);
    let raw = format!(
        "{A82_RARE_WORD} https://{A82_USER}:{A82_PASSWORD}@example.test/session?token={A82_QUERY_TOKEN}{A82_FRAGMENT} \"{A82_QUOTED}\""
    );
    let fail_args = args(&[
        "--turn-script",
        "end-turn",
        "--load-session",
        "--fail-load",
        "--load-error-message",
        raw.as_str(),
        "--session-id",
        "new-session",
    ]);
    save_agent(
        &rig,
        "cmd-load-log-a82-fail",
        agent_settings(&fake_agent_path(), &fail_args),
    )
    .await;
    let (second_run, projection) =
        send_a82_turn(&rig, "cmd-send-2", "message-2", "Second message").await;
    assert_a82_timeline(&projection, &second_run);
    assert_a82_logs();
    stop_rig(rig).await;
}

async fn send_a82_turn(
    rig: &provider_worker_support::WorkerRig,
    cmd: &str,
    msg: &str,
    text: &str,
) -> (String, ThreadProjection) {
    let run_id = turn_support::send_run_id(
        &rig.system.handle(),
        cmd,
        A82_THREAD_ID,
        msg,
        text,
        DeliveryChoice::Automatic,
    )
    .await;
    let projection =
        turn_support::wait_run_status(rig, A82_THREAD_ID, &run_id, THREAD_STATUS_COMPLETED).await;
    (run_id, projection)
}

fn assert_a82_timeline(projection: &ThreadProjection, run_id: &str) {
    let notices: Vec<_> = projection
        .items
        .iter()
        .filter(|item| {
            item.item_type == ACTIVITY_ITEM_TYPE_NOTICE
                && turn_support::body_text(item, "text") == Some(CONVERSATION_LOST_NOTICE_TEXT)
        })
        .collect();
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].run_id.as_deref(), Some(run_id));
    let message = projection
        .items
        .iter()
        .find(|item| item.item_id == "message-2")
        .expect("second message item");
    assert!(notices[0].ordinal < message.ordinal);
    for item in &projection.items {
        let encoded = to_text(item).expect("encode item");
        let debug = format!("{item:?}");
        for forbidden in A82_FORBIDDEN_PARTS {
            assert!(!encoded.contains(forbidden));
            assert!(!debug.contains(forbidden));
        }
    }
}

fn assert_a82_logs() {
    let logs = captured_logs();
    let load_lines: Vec<&str> = logs
        .lines()
        .filter(|line| line.contains(LOAD_FAILED_EVENT))
        .collect();
    assert!(
        load_lines
            .iter()
            .any(|line| line.contains(LOAD_FAILED_FIXED_TEXT)),
        "load log missing fixed error words: {load_lines:?}"
    );
    for line in logs.lines() {
        for forbidden in A82_FORBIDDEN_PARTS {
            assert!(!line.contains(forbidden), "log holds {forbidden}: {line}");
        }
    }
}
