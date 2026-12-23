use std::io::Error as IoError;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use super::*;

const EPERM_ERRNO: i32 = 1;
const EXIT_CODE: i32 = 7;
const BOUND_MS: u64 = 100;
const BOUND_TOLERANCE_MS: u64 = 1_000;
const WAIT_TIMEOUT_MS: u64 = 2_000;
const KILL_SIGNAL: i32 = 9;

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
        let (input_close, _input_rx) = watch::channel(false);
        let started = Instant::now();
        let exit = timeout(
            Duration::from_millis(WAIT_TIMEOUT_MS),
            wait_for_child(&mut tree, &mut control, &input_close, BOUND_MS),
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
