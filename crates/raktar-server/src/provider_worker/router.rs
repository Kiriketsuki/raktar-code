use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::{mpsc, oneshot, watch};

use super::worker::{CloseReason, WorkerCommand};

pub(super) struct WorkerSlot {
    pub(super) thread_id: String,
    pub(super) configured_provider: String,
    pub(super) alive: Arc<AtomicBool>,
    pub(super) commands: mpsc::Sender<WorkerCommand>,
    pub(super) close_signal: watch::Sender<bool>,
}

pub(super) struct ClosingSlot {
    pub(super) thread_id: String,
    pub(super) commands: mpsc::Sender<WorkerCommand>,
    pub(super) close_id: u64,
    pub(super) sender: watch::Sender<bool>,
    pub(super) receiver: watch::Receiver<bool>,
}

#[derive(Default)]
pub(super) struct RouterState {
    pub(super) slots: HashMap<String, WorkerSlot>,
    pub(super) thread_slot: HashMap<String, String>,
    pub(super) closing: HashMap<String, (u64, watch::Sender<bool>)>,
    pub(super) provider_generations: HashMap<String, u64>,
    next_close_id: u64,
}

impl RouterState {
    pub(super) fn insert_worker(
        &mut self,
        worker_id: String,
        thread_id: String,
        configured_provider: String,
        alive: Arc<AtomicBool>,
        commands: mpsc::Sender<WorkerCommand>,
        close_signal: watch::Sender<bool>,
    ) {
        self.thread_slot
            .insert(thread_id.clone(), worker_id.clone());
        self.slots.insert(
            worker_id,
            WorkerSlot {
                thread_id,
                configured_provider,
                alive,
                commands,
                close_signal,
            },
        );
    }

    pub(super) fn remove_worker(&mut self, worker_id: &str) -> Option<mpsc::Sender<WorkerCommand>> {
        let slot = self.slots.remove(worker_id)?;
        slot.close_signal.send_replace(true);
        self.clear_thread_slot(&slot.thread_id, worker_id);
        Some(slot.commands)
    }

    pub(super) fn remove_thread(&mut self, thread_id: &str) {
        if let Some(worker_id) = self.thread_slot.remove(thread_id) {
            self.slots.remove(&worker_id);
        }
    }

    pub(super) fn provider_generation(&self, provider_id: &str) -> u64 {
        self.provider_generations
            .get(provider_id)
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn closing_receiver(&self, thread_id: &str) -> Option<watch::Receiver<bool>> {
        self.closing
            .get(thread_id)
            .map(|(_, sender)| sender.subscribe())
    }

    pub(super) fn take_thread_worker(&mut self, thread_id: &str) -> Option<ClosingSlot> {
        let worker_id = self.thread_slot.get(thread_id).cloned()?;
        let alive = self
            .slots
            .get(&worker_id)
            .is_some_and(|slot| slot.alive.load(Ordering::SeqCst));
        if !alive {
            self.remove_thread(thread_id);
            return None;
        }
        let slot = self.slots.remove(&worker_id)?;
        slot.close_signal.send_replace(true);
        self.clear_thread_slot(thread_id, &worker_id);
        Some(self.register_closing_slot(slot))
    }

    pub(super) fn take_provider_workers(&mut self, provider_id: &str) -> Vec<ClosingSlot> {
        let generation = self
            .provider_generations
            .entry(provider_id.to_string())
            .or_insert(0);
        *generation = generation.wrapping_add(1);

        let worker_ids: Vec<String> = self
            .slots
            .iter()
            .filter(|(_, slot)| slot.configured_provider == provider_id)
            .map(|(worker_id, _)| worker_id.clone())
            .collect();

        let mut closing = Vec::new();
        for worker_id in worker_ids {
            let Some(slot) = self.slots.remove(&worker_id) else {
                continue;
            };
            slot.close_signal.send_replace(true);
            self.clear_thread_slot(&slot.thread_id, &worker_id);
            if slot.alive.load(Ordering::SeqCst) {
                closing.push(self.register_closing_slot(slot));
            }
        }
        closing
    }

    fn clear_thread_slot(&mut self, thread_id: &str, worker_id: &str) {
        if self
            .thread_slot
            .get(thread_id)
            .is_some_and(|stored| stored == worker_id)
        {
            self.thread_slot.remove(thread_id);
        }
    }

    fn register_closing_slot(&mut self, slot: WorkerSlot) -> ClosingSlot {
        let close_id = self.next_close_id;
        self.next_close_id = self.next_close_id.wrapping_add(1);
        let (sender, receiver) = watch::channel(false);
        self.closing
            .insert(slot.thread_id.clone(), (close_id, sender.clone()));
        ClosingSlot {
            thread_id: slot.thread_id,
            commands: slot.commands,
            close_id,
            sender,
            receiver,
        }
    }
}

pub(super) fn live_worker_commands(
    router: &RouterState,
    thread_id: &str,
) -> Option<mpsc::Sender<WorkerCommand>> {
    let worker_id = router.thread_slot.get(thread_id)?;
    let slot = router.slots.get(worker_id)?;
    if slot.alive.load(Ordering::SeqCst) {
        Some(slot.commands.clone())
    } else {
        None
    }
}

pub(super) fn spawn_thread_worker_close(
    commands: mpsc::Sender<WorkerCommand>,
    sender: watch::Sender<bool>,
    thread_id: String,
    router: Arc<tokio::sync::Mutex<RouterState>>,
    close_id: u64,
    reason: CloseReason,
) {
    tokio::spawn(async move {
        let (reply, reply_rx) = oneshot::channel();
        if commands
            .send(WorkerCommand::Close { reply, reason })
            .await
            .is_ok()
        {
            // A dropped reply sender means the worker exited before replying.
            let _ = reply_rx.await;
        }
        {
            let mut router = router.lock().await;
            if router
                .closing
                .get(&thread_id)
                .is_some_and(|(id, _)| *id == close_id)
            {
                router.closing.remove(&thread_id);
            }
        }
        sender.send_replace(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_worker(
        router: &mut RouterState,
        worker_id: &str,
        thread_id: &str,
        provider_id: &str,
        alive: bool,
    ) {
        let (commands, _) = mpsc::channel(1);
        let (close_signal, _) = watch::channel(false);
        router.insert_worker(
            worker_id.to_string(),
            thread_id.to_string(),
            provider_id.to_string(),
            Arc::new(AtomicBool::new(alive)),
            commands,
            close_signal,
        );
    }

    #[test]
    fn b206_take_provider_workers_removes_only_matching_provider_and_bumps_generation() {
        let mut router = RouterState::default();
        add_worker(&mut router, "worker-1", "thread-1", "local", true);
        add_worker(&mut router, "worker-2", "thread-2", "local", false);
        add_worker(&mut router, "worker-3", "thread-3", "other", true);

        assert_eq!(router.provider_generation("local"), 0);
        assert_eq!(router.provider_generation("other"), 0);

        let taken = router.take_provider_workers("local");
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].thread_id, "thread-1");
        assert_eq!(router.provider_generation("local"), 1);
        assert_eq!(router.provider_generation("other"), 0);
        assert!(!router.slots.contains_key("worker-1"));
        assert!(!router.slots.contains_key("worker-2"));
        assert!(router.slots.contains_key("worker-3"));
        assert!(!router.thread_slot.contains_key("thread-1"));
        assert!(!router.thread_slot.contains_key("thread-2"));
        assert!(router.thread_slot.contains_key("thread-3"));
        assert!(router.closing_receiver("thread-1").is_some());
        assert!(router.closing_receiver("thread-2").is_none());
    }

    #[test]
    fn b206_take_provider_workers_bumps_generation_even_without_live_workers() {
        let mut router = RouterState::default();

        let first = router.take_provider_workers("local");
        assert!(first.is_empty());
        assert_eq!(router.provider_generation("local"), 1);

        let second = router.take_provider_workers("local");
        assert!(second.is_empty());
        assert_eq!(router.provider_generation("local"), 2);
    }

    #[tokio::test]
    async fn b207_b128_close_removes_closing_entry_before_waking_waiter() {
        let (commands, mut inbox) = mpsc::channel(1);
        let (close_signal, _) = watch::channel(false);
        let mut initial_router = RouterState::default();
        initial_router.insert_worker(
            "worker-1".to_string(),
            "thread-1".to_string(),
            "local".to_string(),
            Arc::new(AtomicBool::new(true)),
            commands,
            close_signal,
        );
        let mut taken = initial_router.take_provider_workers("local");
        assert_eq!(taken.len(), 1);
        let mut closing = taken.remove(0);
        let router = Arc::new(tokio::sync::Mutex::new(initial_router));

        spawn_thread_worker_close(
            closing.commands,
            closing.sender,
            closing.thread_id,
            Arc::clone(&router),
            closing.close_id,
            CloseReason::SettingsChanged,
        );

        let Some(WorkerCommand::Close { reply, .. }) = inbox.recv().await else {
            panic!("expected close command");
        };
        assert!(reply.send(()).is_ok());

        let wait_result = closing.receiver.wait_for(|done| *done).await;
        assert!(wait_result.is_ok());
        assert!(router.lock().await.closing_receiver("thread-1").is_none());
    }
}
