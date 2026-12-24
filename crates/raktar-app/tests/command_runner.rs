use std::future::{pending, poll_fn};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use raktar_app::command_runner::CommandRunner;
use raktar_client::{ClientError, ClientErrorKind, FailureReason};

struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a1_pending_call_never_blocks_ready_calls_and_clear_drops_it() {
    let mut runner = CommandRunner::<u32>::new();
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = DropFlag(dropped.clone());
    runner.start("stuck".to_string(), async move {
        let _keep = flag;
        pending::<u32>().await
    });
    runner.start("ready".to_string(), async move { 7 });
    assert_eq!(runner.poll_ready(), vec![("ready".to_string(), 7_u32)]);
    assert!(!runner.is_empty());
    assert!(!dropped.load(Ordering::SeqCst));
    runner.clear();
    assert!(runner.is_empty());
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn a1_two_calls_keep_their_command_ids() {
    let mut runner = CommandRunner::<&'static str>::new();
    let first_ready = Arc::new(AtomicBool::new(false));
    let second_ready = Arc::new(AtomicBool::new(false));
    let first_flag = first_ready.clone();
    let second_flag = second_ready.clone();
    runner.start(
        "cmd-a".to_string(),
        poll_fn(move |_| {
            if first_flag.load(Ordering::SeqCst) {
                Poll::Ready("a")
            } else {
                Poll::Pending
            }
        }),
    );
    runner.start(
        "cmd-b".to_string(),
        poll_fn(move |_| {
            if second_flag.swap(true, Ordering::SeqCst) {
                Poll::Ready("b")
            } else {
                Poll::Pending
            }
        }),
    );
    assert!(runner.poll_ready().is_empty());
    first_ready.store(true, Ordering::SeqCst);
    assert_eq!(
        runner.poll_ready(),
        vec![("cmd-a".to_string(), "a"), ("cmd-b".to_string(), "b")]
    );
}

#[test]
fn a1_lost_connection_during_call_ends_with_its_command_id() {
    let mut runner = CommandRunner::<Result<(), ClientError>>::new();
    let pending_once = Arc::new(AtomicBool::new(false));
    let flag = pending_once.clone();
    runner.start(
        "cmd-lost".to_string(),
        poll_fn(move |_| {
            if flag.swap(true, Ordering::SeqCst) {
                Poll::Ready(Err(ClientError::transport(
                    FailureReason::ConnectionBreak,
                    "the connection broke",
                )))
            } else {
                Poll::Pending
            }
        }),
    );
    assert!(runner.poll_ready().is_empty());
    let ready = runner.poll_ready();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].0, "cmd-lost");
    let error = ready[0].1.as_ref().expect_err("transport error");
    assert_eq!(error.kind(), &ClientErrorKind::Transport);
    assert!(runner.is_empty());
}
