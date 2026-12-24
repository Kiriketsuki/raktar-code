use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::pin::Pin;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc;
use futures::io::{AsyncRead, AsyncWrite};
use raktar_provider_acp::{
    AcpConnection, AcpOptions, ActivityBody, ActivityItemChange, ActivityKind, ActivityStatus,
    ApprovalDecision, ApprovalKind, ApprovalRequest, PermissionMode, TurnEvent, TurnRequest,
    TurnStatus, WorkStyle,
};

const TEST_TIMEOUT: Duration = Duration::from_secs(60);

#[tokio::test]
async fn full_turn_through_fake_agent_streams_text_and_closes_tool() {
    tokio::time::timeout(TEST_TIMEOUT, run_full_turn())
        .await
        .expect("full turn timed out")
        .expect("full turn failed");
}

async fn run_full_turn() -> Result<(), Box<dyn std::error::Error>> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_raktar-fake-agent"))
        .args(["--turn-script", "full", "--models", "model-a=Alpha"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("fake agent stdin is unavailable"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("fake agent stdout is unavailable"))?;
    let result = run_driver(ChildWriter::new(stdin), ChildReader::new(stdout)).await;
    if result.is_ok() {
        let status = child.wait()?;
        if !status.success() {
            return Err(format!("fake agent exited with {status}").into());
        }
    } else {
        // The child may already have exited, so a failed kill or wait is expected.
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

async fn run_driver<W, R>(outgoing: W, incoming: R) -> Result<(), Box<dyn std::error::Error>>
where
    W: AsyncWrite + Send + 'static,
    R: AsyncRead + Send + 'static,
{
    let mut connection = AcpConnection::open(outgoing, incoming, AcpOptions::default()).await?;
    let _initialize = connection.initialize().await?;
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    let session = connection.open_session(folder).await?;
    assert_eq!(session.models.models.len(), 1);
    // The permission mode rules (spec 05 B32 to B36) belong to issue 95. The driver asks in each mode for now.
    connection
        .start_turn(TurnRequest {
            message: "Run the full scripted turn".to_owned(),
            model: "model-a".to_owned(),
            permission_mode: PermissionMode::Unrestricted,
            work_style: WorkStyle::Normal,
        })
        .await?;

    let mut events = Vec::new();
    let mut approvals = Vec::new();
    loop {
        let event = connection.next_turn_event().await?;
        if let TurnEvent::ApprovalRequest(request) = &event {
            approvals.push(request.clone());
            connection.answer_approval(&request.request_id, ApprovalDecision::Approve)?;
        }
        let is_end = matches!(event, TurnEvent::End(_));
        events.push(event);
        if is_end {
            break;
        }
    }
    connection.close()?;
    assert_full_turn(&events, &approvals);
    Ok(())
}

struct ChildWriter {
    stdin: Option<ChildStdin>,
}

impl ChildWriter {
    fn new(stdin: ChildStdin) -> Self {
        Self { stdin: Some(stdin) }
    }
}

impl AsyncWrite for ChildWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "child stdin is closed",
            )));
        };
        Poll::Ready(stdin.write(buf))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        Poll::Ready(stdin.flush())
    }

    fn poll_close(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.stdin.take();
        Poll::Ready(Ok(()))
    }
}

struct ChildReader {
    receiver: mpsc::UnboundedReceiver<io::Result<Vec<u8>>>,
    pending: Vec<u8>,
}

impl ChildReader {
    fn new(mut stdout: ChildStdout) -> Self {
        let (sender, receiver) = mpsc::unbounded();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 4096];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        if sender.unbounded_send(Ok(buffer[..count].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        let _ = sender.unbounded_send(Err(error));
                        break;
                    }
                }
            }
        });
        Self {
            receiver,
            pending: Vec::new(),
        }
    }
}

impl AsyncRead for ChildReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        if self.pending.is_empty() {
            match self.receiver.poll_next_unpin(cx) {
                Poll::Ready(Some(Ok(chunk))) => self.pending = chunk,
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Err(error)),
                Poll::Ready(None) => return Poll::Ready(Ok(0)),
                Poll::Pending => return Poll::Pending,
            }
        }
        let count = self.pending.len().min(buf.len());
        buf[..count].copy_from_slice(&self.pending[..count]);
        self.pending.drain(..count);
        Poll::Ready(Ok(count))
    }
}

fn assert_full_turn(events: &[TurnEvent], approvals: &[ApprovalRequest]) {
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].kind, ApprovalKind::Command);
    assert_eq!(approvals[0].prompt, "Run scripted tool");
    assert_end(events);
    assert_streamed_text(events);
    assert_tool(events);
}

fn assert_end(events: &[TurnEvent]) {
    let end = events
        .iter()
        .find_map(|event| match event {
            TurnEvent::End(end) => Some(end),
            _ => None,
        })
        .expect("turn end");
    assert_eq!(end.status, TurnStatus::Completed);
    assert!(end.error_item.is_none());
}

fn assert_streamed_text(events: &[TurnEvent]) {
    let changes: Vec<&ActivityItemChange> = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) => Some(change),
            _ => None,
        })
        .collect();
    let messages: Vec<&ActivityItemChange> = changes
        .iter()
        .copied()
        .filter(|change| change.kind == ActivityKind::Message)
        .collect();
    let message_start = messages
        .iter()
        .copied()
        .find(|change| text(change) == "Stream")
        .expect("first streamed text");
    assert!(message_start.streaming);
    assert_eq!(
        text_parts(&messages, &message_start.item_id),
        "Streaming text."
    );
    let message_end = messages
        .iter()
        .copied()
        .find(|change| change.item_id == message_start.item_id && !change.streaming)
        .expect("completed streamed text");
    assert_eq!(message_end.status, ActivityStatus::Completed);
    assert_eq!(text(message_end), "");
    assert!(messages.iter().any(|change| text(change) == "Done."));
    assert!(
        messages
            .iter()
            .any(|change| text(change) == "Permission choice: allow-once")
    );
}

fn assert_tool(events: &[TurnEvent]) {
    let tool = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Activity(change) => Some(change),
            _ => None,
        })
        .rfind(|change| change.kind == ActivityKind::Command)
        .expect("tool item");
    assert_eq!(tool.status, ActivityStatus::Completed);
    assert!(!tool.streaming);
    match &tool.body {
        ActivityBody::Tool {
            title,
            input,
            output,
            ..
        } => {
            assert_eq!(title, "Run scripted tool");
            assert!(
                input
                    .as_deref()
                    .is_some_and(|value| value.contains("echo hello"))
            );
            assert_eq!(output.as_deref(), Some("hello"));
        }
        other => panic!("expected tool body, got {other:?}"),
    }
}

fn text(change: &ActivityItemChange) -> &str {
    match &change.body {
        ActivityBody::TextPart { text } => text,
        _ => "",
    }
}

fn text_parts(changes: &[&ActivityItemChange], item_id: &str) -> String {
    changes
        .iter()
        .copied()
        .filter(|change| change.item_id == item_id)
        .map(text)
        .collect()
}
