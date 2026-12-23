//! Test-only pause points on the catalog snapshot read path.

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
    let _ = gate.entered.send(());
    let _ = gate.release.await;
}
