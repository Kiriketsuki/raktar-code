use std::io::Error as IoError;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::timeout;

use super::*;

const EPERM_ERRNO: i32 = 1;
const EIO_ERRNO: i32 = 5;
const EXIT_CODE: i32 = 7;
const BOUND_MS: u64 = 100;
const BOUND_TOLERANCE_MS: u64 = 500;
const WAIT_TIMEOUT_MS: u64 = 2_000;
const KILL_SIGNAL: i32 = 9;
const STOP_GRACE_MS: u64 = 0;

#[derive(Debug)]
struct FailingGroupChild {
    status: ExitStatus,
}

impl ChildWrapper for FailingGroupChild {
    fn inner(&self) -> &dyn ChildWrapper {
        self
    }

    fn inner_mut(&mut self) -> &mut dyn ChildWrapper {
        self
    }

    fn into_inner(self: Box<Self>) -> Box<dyn ChildWrapper> {
        self
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>, IoError> {
        Ok(Some(self.status))
    }

    fn start_kill(&mut self) -> Result<(), IoError> {
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }

    fn signal(&self, _signal: i32) -> Result<(), IoError> {
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }
}

#[derive(Debug)]
struct ExitAfterSignalErrorChild {
    status: ExitStatus,
    looks_before_exit: usize,
    normal_end_succeeds: bool,
    looks: AtomicUsize,
}

impl ExitAfterSignalErrorChild {
    fn new(exit_code: Option<i32>, looks_before_exit: usize, normal_end_succeeds: bool) -> Self {
        Self {
            status: exit_status(exit_code),
            looks_before_exit,
            normal_end_succeeds,
            looks: AtomicUsize::new(0),
        }
    }
}

impl ChildWrapper for ExitAfterSignalErrorChild {
    fn inner(&self) -> &dyn ChildWrapper {
        self
    }

    fn inner_mut(&mut self) -> &mut dyn ChildWrapper {
        self
    }

    fn into_inner(self: Box<Self>) -> Box<dyn ChildWrapper> {
        self
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>, IoError> {
        let look = self.looks.fetch_add(1, Ordering::SeqCst);
        if look < self.looks_before_exit {
            Ok(None)
        } else {
            Ok(Some(self.status))
        }
    }

    fn start_kill(&mut self) -> Result<(), IoError> {
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }

    fn signal(&self, signal: i32) -> Result<(), IoError> {
        if self.normal_end_succeeds && signal == SIGNAL_TERM {
            return Ok(());
        }
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }
}

#[derive(Debug)]
struct FailingExitReadChild {
    looks: AtomicUsize,
}

impl FailingExitReadChild {
    fn new() -> Self {
        Self {
            looks: AtomicUsize::new(0),
        }
    }
}

impl ChildWrapper for FailingExitReadChild {
    fn inner(&self) -> &dyn ChildWrapper {
        self
    }

    fn inner_mut(&mut self) -> &mut dyn ChildWrapper {
        self
    }

    fn into_inner(self: Box<Self>) -> Box<dyn ChildWrapper> {
        self
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>, IoError> {
        let look = self.looks.fetch_add(1, Ordering::SeqCst);
        if look == 0 {
            Ok(None)
        } else {
            Err(IoError::from_raw_os_error(EIO_ERRNO))
        }
    }

    fn start_kill(&mut self) -> Result<(), IoError> {
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }

    fn signal(&self, _signal: i32) -> Result<(), IoError> {
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }
}

#[derive(Debug)]
struct RunningGroupErrorChild;

impl ChildWrapper for RunningGroupErrorChild {
    fn inner(&self) -> &dyn ChildWrapper {
        self
    }

    fn inner_mut(&mut self) -> &mut dyn ChildWrapper {
        self
    }

    fn into_inner(self: Box<Self>) -> Box<dyn ChildWrapper> {
        self
    }

    fn try_wait(&mut self) -> Result<Option<ExitStatus>, IoError> {
        Ok(None)
    }

    fn start_kill(&mut self) -> Result<(), IoError> {
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }

    fn signal(&self, _signal: i32) -> Result<(), IoError> {
        Err(IoError::from_raw_os_error(EPERM_ERRNO))
    }
}

fn exit_status(exit_code: Option<i32>) -> ExitStatus {
    match exit_code {
        Some(code) => ExitStatus::from_raw(code << 8),
        None => ExitStatus::from_raw(KILL_SIGNAL),
    }
}

#[tokio::test]
async fn b151_a46_failed_group_signals_keep_the_exit_code_at_the_bound() {
    for expected in [Some(EXIT_CODE), None] {
        let mut tree = ChildTree {
            child: Box::new(FailingGroupChild {
                status: exit_status(expected),
            }),
        };
        let (_control_tx, mut control) = mpsc::channel(1);
        let (_force_tx, force) = watch::channel(false);
        let (input_close, _input_rx) = watch::channel(false);
        let started = Instant::now();
        let exit = timeout(
            Duration::from_millis(WAIT_TIMEOUT_MS),
            wait_for_child(&mut tree, &mut control, &force, &input_close, BOUND_MS),
        )
        .await
        .expect("wait ended at the bound")
        .expect("wait did not fail");
        assert_eq!(exit.status.code(), expected);
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(BOUND_MS));
        assert!(
            elapsed <= Duration::from_millis(BOUND_MS + BOUND_TOLERANCE_MS),
            "wait passed the B151 bound: {elapsed:?}"
        );
    }
}

#[tokio::test]
async fn stop_reads_the_exit_again_after_a_failed_group_signal() {
    let mut tree = ChildTree {
        child: Box::new(ExitAfterSignalErrorChild::new(Some(EXIT_CODE), 1, false)),
    };
    let (control_tx, mut control) = mpsc::channel(1);
    let (_force_tx, force) = watch::channel(false);
    let (input_close, _input_rx) = watch::channel(false);
    let (reply_tx, reply_rx) = oneshot::channel();
    control_tx
        .send(ControlMessage::Stop {
            grace_ms: BOUND_MS,
            reply: reply_tx,
        })
        .await
        .expect("send stop");
    let exit = timeout(
        Duration::from_millis(WAIT_TIMEOUT_MS),
        wait_for_child(&mut tree, &mut control, &force, &input_close, BOUND_MS),
    )
    .await
    .expect("wait ended")
    .expect("wait did not fail");
    assert_eq!(exit.status.code(), Some(EXIT_CODE));
    assert_eq!(
        reply_rx.await.expect("stop reply"),
        HostReply::ProcessStopped
    );
}

#[tokio::test]
async fn stop_keeps_the_error_when_the_agent_still_runs() {
    let mut tree = ChildTree {
        child: Box::new(RunningGroupErrorChild),
    };
    let (control_tx, mut control) = mpsc::channel(1);
    let (_force_tx, force) = watch::channel(false);
    let (input_close, _input_rx) = watch::channel(false);
    let (reply_tx, reply_rx) = oneshot::channel();
    control_tx
        .send(ControlMessage::Stop {
            grace_ms: BOUND_MS,
            reply: reply_tx,
        })
        .await
        .expect("send stop");
    let result = timeout(
        Duration::from_millis(WAIT_TIMEOUT_MS),
        wait_for_child(&mut tree, &mut control, &force, &input_close, BOUND_MS),
    )
    .await
    .expect("wait ended");
    let error = match result {
        Ok(_) => panic!("stop error stays"),
        Err(error) => error,
    };
    assert_eq!(error.raw_os_error(), Some(EPERM_ERRNO));
    assert_eq!(
        reply_rx.await.expect("stop reply"),
        HostReply::error(HostErrorTag::ProcessStopFailed)
    );
}

#[tokio::test]
async fn stop_keeps_the_group_signal_error_when_the_exit_read_fails() {
    let mut tree = ChildTree {
        child: Box::new(FailingExitReadChild::new()),
    };
    let (control_tx, mut control) = mpsc::channel(1);
    let (_force_tx, force) = watch::channel(false);
    let (input_close, _input_rx) = watch::channel(false);
    let (reply_tx, reply_rx) = oneshot::channel();
    control_tx
        .send(ControlMessage::Stop {
            grace_ms: BOUND_MS,
            reply: reply_tx,
        })
        .await
        .expect("send stop");
    let result = timeout(
        Duration::from_millis(WAIT_TIMEOUT_MS),
        wait_for_child(&mut tree, &mut control, &force, &input_close, BOUND_MS),
    )
    .await
    .expect("wait ended");
    let error = match result {
        Ok(_) => panic!("stop error stays"),
        Err(error) => error,
    };
    assert_eq!(error.raw_os_error(), Some(EPERM_ERRNO));
    assert_eq!(
        reply_rx.await.expect("stop reply"),
        HostReply::error(HostErrorTag::ProcessStopFailed)
    );
}

#[tokio::test]
async fn control_close_reads_the_exit_again_after_a_failed_force_end() {
    let mut tree = ChildTree {
        child: Box::new(ExitAfterSignalErrorChild::new(Some(EXIT_CODE), 1, false)),
    };
    let (control_tx, mut control) = mpsc::channel(1);
    drop(control_tx);
    let (_force_tx, force) = watch::channel(false);
    let (input_close, _input_rx) = watch::channel(false);
    let exit = timeout(
        Duration::from_millis(WAIT_TIMEOUT_MS),
        wait_for_child(&mut tree, &mut control, &force, &input_close, BOUND_MS),
    )
    .await
    .expect("wait ended")
    .expect("wait did not fail");
    assert_eq!(exit.status.code(), Some(EXIT_CODE));
}

#[tokio::test]
async fn force_deadline_reads_the_exit_again_after_a_failed_force_end() {
    let mut tree = ChildTree {
        child: Box::new(ExitAfterSignalErrorChild::new(Some(EXIT_CODE), 2, true)),
    };
    let (control_tx, mut control) = mpsc::channel(1);
    let (_force_tx, force) = watch::channel(false);
    let (input_close, _input_rx) = watch::channel(false);
    let (reply_tx, reply_rx) = oneshot::channel();
    control_tx
        .send(ControlMessage::Stop {
            grace_ms: STOP_GRACE_MS,
            reply: reply_tx,
        })
        .await
        .expect("send stop");
    let exit = timeout(
        Duration::from_millis(WAIT_TIMEOUT_MS),
        wait_for_child(&mut tree, &mut control, &force, &input_close, BOUND_MS),
    )
    .await
    .expect("wait ended")
    .expect("wait did not fail");
    assert_eq!(exit.status.code(), Some(EXIT_CODE));
    assert_eq!(
        reply_rx.await.expect("stop reply"),
        HostReply::ProcessStopped
    );
}
