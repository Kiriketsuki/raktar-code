use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PromptRequest,
    SessionNotification, SessionUpdate, StopReason, TextContent,
};
use agent_client_protocol::{Client, Error};
use futures::channel::oneshot;

use super::*;
use crate::options::ScriptOptions;

const CANCEL_TEST_STEP: Duration = Duration::from_secs(1);
const CANCEL_TEST_TIMEOUT: Duration = Duration::from_secs(30);
const LONG_CANCEL_GROWTH_MS: &str = "10000";

struct TempFolder {
    path: PathBuf,
}

impl TempFolder {
    fn new(name: &str) -> Self {
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("raktar-fake-agent-unit-{pid}-{name}"));
        // Best-effort cleanup of any leftover folder from a previous run.
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create unit test folder");
        Self { path }
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        // Best-effort cleanup on test exit so Drop never panics.
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn stream_cancel_clears_the_mark_before_next_prompt() {
    std::thread::Builder::new()
        .stack_size(crate::AGENT_STACK_SIZE)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("build unit test runtime");
            runtime.block_on(async {
                assert_sleep_or_cancel_clears_mark().await;
                assert_long_cancel_clears_mark().await;
            });
        })
        .expect("spawn unit test thread")
        .join()
        .expect("join unit test thread");
}

async fn assert_sleep_or_cancel_clears_mark() {
    CANCEL_RECEIVED.store(true, Ordering::SeqCst);
    let cancelled = sleep_or_cancel(CANCEL_TEST_STEP).await;
    assert!(cancelled);
    assert!(!CANCEL_RECEIVED.load(Ordering::SeqCst));
}

async fn assert_long_cancel_clears_mark() {
    let folder = TempFolder::new("long-cancel-mark");
    let args = vec![
        format!("--by-hand={}", folder.path.display()),
        "--by-hand-growth-ms".to_owned(),
        LONG_CANCEL_GROWTH_MS.to_owned(),
    ];
    let options = ScriptOptions::from_args(args).expect("parse by-hand options");
    let (chunk_tx, chunk_rx) = oneshot::channel::<()>();
    let chunk_sender = Arc::new(Mutex::new(Some(chunk_tx)));
    let cwd = folder.path.clone();
    tokio::time::timeout(
        CANCEL_TEST_TIMEOUT,
        Client
            .v1()
            .name("by-hand-cancel-unit-test")
            .on_receive_notification(
                async move |notification: SessionNotification, _cx| {
                    if matches!(notification.update, SessionUpdate::AgentMessageChunk(_))
                        && let Some(sender) = chunk_sender.lock().expect("signal lock").take()
                    {
                        // The receiver is dropped if the prompt ended before the first chunk.
                        let _ = sender.send(());
                    }
                    Ok(())
                },
                agent_client_protocol::on_receive_notification!(),
            )
            .connect_with(crate::build_agent(options), async move |cx| {
                run_cancelled_long_and_check_mark(cx, cwd, chunk_rx).await
            }),
    )
    .await
    .expect("in-process long cancel timed out")
    .expect("in-process long cancel run");
}

async fn run_cancelled_long_and_check_mark(
    cx: ConnectionTo<agent_client_protocol::Agent>,
    cwd: PathBuf,
    chunk_rx: oneshot::Receiver<()>,
) -> Result<(), Error> {
    let _initialize = cx
        .send_request(InitializeRequest::new(ProtocolVersion::V1))
        .block_task()
        .await?;
    let session = cx
        .send_request(NewSessionRequest::new(cwd))
        .block_task()
        .await?;
    let session_id = session.session_id;
    let prompt_cx = cx.clone();
    let prompt_session = session_id.clone();
    let prompt = async move {
        prompt_cx
            .send_request(PromptRequest::new(
                prompt_session,
                vec![ContentBlock::Text(TextContent::new("long"))],
            ))
            .block_task()
            .await
    };
    tokio::pin!(prompt);
    let signal = tokio::select! {
        result = &mut prompt => {
            let response = result?;
            panic!("long finished before cancel: {:?}", response.stop_reason);
        }
        signal = chunk_rx => signal,
    };
    assert!(signal.is_ok(), "first chunk signal closed early");
    cx.send_notification(CancelNotification::new(session_id))?;
    let response = prompt.await?;
    assert_eq!(response.stop_reason, StopReason::Cancelled);
    assert!(
        !CANCEL_RECEIVED.load(Ordering::SeqCst),
        "stream_chunks must clear CANCEL_RECEIVED right after a cancelled turn"
    );
    Ok(())
}
