use std::future::Future;
use std::time::Duration;

use futures::channel::oneshot;
use futures::future::Either;

pub const TEST_TIMEOUT: Duration = Duration::from_secs(60);
// Longer than TEST_TIMEOUT, so only an agent update can end the wait.
pub const WAIT_PAST_TEST_TIMEOUT: Duration = Duration::from_secs(120);

pub struct TestTimeout;

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    futures::executor::block_on(future)
}

pub async fn timed<F: Future>(future: F, limit: Duration) -> Result<F::Output, TestTimeout> {
    let (cancel_tx, cancel_rx) = std::sync::mpsc::channel::<()>();
    let (done_tx, done_rx) = oneshot::channel();
    std::thread::Builder::new()
        .name("test-timeout-timer".to_owned())
        .spawn(move || {
            if matches!(
                cancel_rx.recv_timeout(limit),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) && done_tx.send(()).is_err()
            {
                // The waiting future already finished or was dropped.
            }
        })
        .expect("timer thread");
    futures::pin_mut!(future);
    let output = match futures::future::select(future, done_rx).await {
        Either::Left((output, _)) => Some(output),
        Either::Right((_, _)) => None,
    };
    drop(cancel_tx);
    output.ok_or(TestTimeout)
}

pub async fn with_timeout<F: Future>(future: F) -> F::Output {
    match timed(future, TEST_TIMEOUT).await {
        Ok(output) => output,
        Err(TestTimeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    }
}

pub fn block_on_with_limit<F: Future>(
    future: F,
    limit: Duration,
) -> Result<F::Output, TestTimeout> {
    block_on(timed(future, limit))
}

pub fn block_on_with_timeout<F: Future>(future: F) -> F::Output {
    match block_on_with_limit(future, TEST_TIMEOUT) {
        Ok(output) => output,
        Err(TestTimeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    }
}
