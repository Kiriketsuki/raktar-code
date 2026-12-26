//! Driver timeout helper over futures without a runtime timer.

use std::future::Future;
use std::pin::Pin;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::task::{Context, Poll};
use std::time::Duration;

use futures::channel::oneshot;

const TIMER_THREAD_NAME: &str = "raktar-acp-timeout";

pub(crate) enum WaitError {
    Elapsed,
    TimerSpawnFailed,
}

pub(crate) async fn run_with_timeout<F: Future>(
    limit: Duration,
    future: F,
) -> Result<F::Output, WaitError> {
    Timeout::start(limit, future)?.await
}

pub(crate) struct Delay {
    ready: oneshot::Receiver<()>,
    cancel: Option<mpsc::Sender<()>>,
}

impl Delay {
    pub(crate) fn start(limit: Duration) -> Result<Self, WaitError> {
        let (cancel_tx, cancel_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = oneshot::channel();
        std::thread::Builder::new()
            .name(TIMER_THREAD_NAME.to_owned())
            .spawn(move || match cancel_rx.recv_timeout(limit) {
                Err(RecvTimeoutError::Timeout) => {
                    // The waiting future may already be dropped.
                    let _ = ready_tx.send(());
                }
                Ok(()) | Err(RecvTimeoutError::Disconnected) => {}
            })
            .map_err(|_| WaitError::TimerSpawnFailed)?;
        Ok(Self {
            ready: ready_rx,
            cancel: Some(cancel_tx),
        })
    }

    pub(crate) fn cancel(&mut self) {
        if let Some(sender) = self.cancel.take() {
            // The timer thread may already have exited after sending.
            let _ = sender.send(());
        }
    }
}

impl Future for Delay {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match Pin::new(&mut self.get_mut().ready).poll(cx) {
            Poll::Ready(_) => Poll::Ready(()),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for Delay {
    fn drop(&mut self) {
        self.cancel();
    }
}

struct Timeout<F> {
    future: Pin<Box<F>>,
    delay: Delay,
}

impl<F: Future> Timeout<F> {
    fn start(limit: Duration, future: F) -> Result<Self, WaitError> {
        Ok(Self {
            future: Box::pin(future),
            delay: Delay::start(limit)?,
        })
    }
}

impl<F: Future> Future for Timeout<F> {
    type Output = Result<F::Output, WaitError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Poll::Ready(output) = this.future.as_mut().poll(cx) {
            this.delay.cancel();
            return Poll::Ready(Ok(output));
        }
        match Pin::new(&mut this.delay).poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(WaitError::Elapsed)),
            Poll::Pending => Poll::Pending,
        }
    }
}
