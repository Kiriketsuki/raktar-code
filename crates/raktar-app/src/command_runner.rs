//! Non-blocking polling of typed client calls on one worker loop.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

type BoxedFuture<T> = Pin<Box<dyn Future<Output = T>>>;

struct RunningCall<T> {
    command_id: String,
    future: BoxedFuture<T>,
}

pub struct CommandRunner<T> {
    running: VecDeque<RunningCall<T>>,
}

impl<T> Default for CommandRunner<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> CommandRunner<T> {
    pub fn new() -> Self {
        Self {
            running: VecDeque::new(),
        }
    }

    pub fn start(&mut self, command_id: String, future: impl Future<Output = T> + 'static) {
        self.running.push_back(RunningCall {
            command_id,
            future: Box::pin(future),
        });
    }

    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }

    pub fn clear(&mut self) {
        self.running.clear();
    }

    pub fn poll_ready(&mut self) -> Vec<(String, T)> {
        let mut ready = Vec::new();
        let mut context = Context::from_waker(Waker::noop());
        let count = self.running.len();
        for _ in 0..count {
            let Some(mut call) = self.running.pop_front() else {
                break;
            };
            match call.future.as_mut().poll(&mut context) {
                Poll::Ready(result) => ready.push((call.command_id, result)),
                Poll::Pending => self.running.push_back(call),
            }
        }
        ready
    }
}
