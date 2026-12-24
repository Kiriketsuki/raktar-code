mod common;
mod provider_worker_support;
mod turn_support;

use std::io;
use std::sync::{Mutex, OnceLock};

use provider_worker_support::{
    agent_settings, args, fake_agent_path, fast_config, save_agent, simple_turn, start_rig,
    stop_rig, turn_request,
};
use raktar_messages::{PermissionMode, WorkStyle};
use raktar_server::provider_worker::{ProviderTurnStatus, SECRET_MARK};
use tracing_subscriber::fmt::MakeWriter;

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
async fn b212_b118_b120_failed_load_log_cleans_secret_and_quoted_part() {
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
    let raw = format!("load failed\nBearer {secret} \"{quoted}\"");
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
    let logs = captured_logs();
    let load_lines: Vec<&str> = logs
        .lines()
        .filter(|line| line.contains("provider_worker_conversation_load_failed"))
        .collect();
    assert!(
        !load_lines.is_empty(),
        "the log capture holds no load failure line: {logs}"
    );
    for line in &load_lines {
        assert!(!line.contains(secret), "load log holds the secret: {line}");
        assert!(
            !line.contains(quoted),
            "load log holds the quoted part: {line}"
        );
    }
    assert!(
        load_lines
            .iter()
            .any(|line| line.contains("load failed Bearer") && line.contains(SECRET_MARK)),
        "load log lost the cleaned prefix: {load_lines:?}"
    );
    assert!(!logs.contains(secret));
    assert!(!logs.contains(quoted));
    stop_rig(rig).await;
}
