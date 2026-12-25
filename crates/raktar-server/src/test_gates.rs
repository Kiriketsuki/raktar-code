//! Test-only pause points for race checks.

use std::sync::{Mutex, OnceLock};

use tokio::sync::oneshot;

/// Point of the catalog snapshot read at which a test pause stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogPausePoint {
    BeforeRead,
    AfterRead,
}

struct PendingGate {
    point: CatalogPausePoint,
    subscription_id: String,
    entered: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

fn gates() -> &'static Mutex<Vec<PendingGate>> {
    static GATES: OnceLock<Mutex<Vec<PendingGate>>> = OnceLock::new();
    GATES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Handle of one armed catalog pause.
pub struct CatalogPause {
    entered: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

impl CatalogPause {
    /// Wait until the armed subscription reaches its pause point.
    pub async fn wait_entered(&mut self) -> bool {
        (&mut self.entered).await.is_ok()
    }

    /// Let the paused subscription continue.
    pub fn release(self) {
        // A dropped receiver means the paused subscription already ended.
        let _ = self.release.send(());
    }
}

/// Arm one pause for a catalog subscription at the given point.
pub async fn arm_catalog_pause(point: CatalogPausePoint, subscription_id: &str) -> CatalogPause {
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    if let Ok(mut list) = gates().lock() {
        list.push(PendingGate {
            point,
            subscription_id: subscription_id.to_string(),
            entered: entered_tx,
            release: release_rx,
        });
    }
    CatalogPause {
        entered: entered_rx,
        release: release_tx,
    }
}

pub(crate) async fn pause_catalog_snapshot(point: CatalogPausePoint, subscription_id: &str) {
    let gate = match gates().lock() {
        Ok(mut list) => {
            let index = list
                .iter()
                .position(|gate| gate.point == point && gate.subscription_id == subscription_id);
            index.map(|index| list.remove(index))
        }
        Err(_) => None,
    };
    let Some(gate) = gate else {
        return;
    };
    // A dropped receiver means the test stopped waiting for entry.
    let _ = gate.entered.send(());
    // A dropped sender means the test released or dropped the pause handle.
    let _ = gate.release.await;
}

struct PendingApprovalGate {
    thread_id: String,
    entered: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

fn approval_gates() -> &'static Mutex<Vec<PendingApprovalGate>> {
    static APPROVAL_GATES: OnceLock<Mutex<Vec<PendingApprovalGate>>> = OnceLock::new();
    APPROVAL_GATES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Handle of one armed approval pause.
pub struct ApprovalPause {
    entered: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

impl ApprovalPause {
    /// Wait until the armed worker reaches the pause after approval input.
    pub async fn wait_entered(&mut self) -> bool {
        (&mut self.entered).await.is_ok()
    }

    /// Let the paused worker continue.
    pub fn release(self) {
        // A dropped receiver means the paused worker already ended.
        let _ = self.release.send(());
    }
}

/// Arm one pause in the provider worker right after approval input returns.
pub async fn arm_approval_pause(thread_id: &str) -> ApprovalPause {
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    if let Ok(mut list) = approval_gates().lock() {
        list.push(PendingApprovalGate {
            thread_id: thread_id.to_string(),
            entered: entered_tx,
            release: release_rx,
        });
    }
    ApprovalPause {
        entered: entered_rx,
        release: release_tx,
    }
}

pub(crate) async fn pause_approval_after_input(thread_id: &str) {
    let gate = match approval_gates().lock() {
        Ok(mut list) => {
            let index = list.iter().position(|gate| gate.thread_id == thread_id);
            index.map(|index| list.remove(index))
        }
        Err(_) => None,
    };
    let Some(gate) = gate else {
        return;
    };
    // A dropped receiver means the test stopped waiting for entry.
    let _ = gate.entered.send(());
    // A dropped sender means the test released or dropped the pause handle.
    let _ = gate.release.await;
}

struct PendingReadyLiveGate {
    state_home: String,
    entered: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

fn ready_live_gates() -> &'static Mutex<Vec<PendingReadyLiveGate>> {
    static READY_LIVE_GATES: OnceLock<Mutex<Vec<PendingReadyLiveGate>>> = OnceLock::new();
    READY_LIVE_GATES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Handle of one armed ready task live loop pause.
pub struct ReadyLivePause {
    entered: oneshot::Receiver<()>,
    release: oneshot::Sender<()>,
}

impl ReadyLivePause {
    /// Wait until the armed ready task reaches the live loop pause.
    pub async fn wait_entered(&mut self) -> bool {
        (&mut self.entered).await.is_ok()
    }

    /// Let the paused ready task continue.
    pub fn release(self) {
        // A dropped receiver means the paused ready task already ended.
        let _ = self.release.send(());
    }
}

/// Arm one pause in the ready task loop before waiting for live events.
pub async fn arm_ready_live_pause(state_home: &str) -> ReadyLivePause {
    let (entered_tx, entered_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    if let Ok(mut list) = ready_live_gates().lock() {
        list.push(PendingReadyLiveGate {
            state_home: state_home.to_string(),
            entered: entered_tx,
            release: release_rx,
        });
    }
    ReadyLivePause {
        entered: entered_rx,
        release: release_tx,
    }
}

pub(crate) async fn pause_ready_live_loop(state_home: &str) {
    let gate = match ready_live_gates().lock() {
        Ok(mut list) => {
            let index = list.iter().position(|gate| gate.state_home == state_home);
            index.map(|index| list.remove(index))
        }
        Err(_) => None,
    };
    let Some(gate) = gate else {
        return;
    };
    // A dropped receiver means the test stopped waiting for entry.
    let _ = gate.entered.send(());
    // A dropped sender means the test released or dropped the pause handle.
    let _ = gate.release.await;
}
