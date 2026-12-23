//! Share a running ready check between check requests.

use std::collections::VecDeque;

use tokio::sync::{mpsc, oneshot};

use super::{CheckKind, ReadyState, start_check};
use crate::host_link::HostLink;
use crate::store_task::StoreHandle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CheckRequestSource {
    Shared,
    Local,
}

pub(super) struct ReadyTrigger {
    pub(super) source: CheckRequestSource,
    pub(super) reply: oneshot::Sender<()>,
}

pub(super) struct TriggerInbox {
    triggers: mpsc::Receiver<ReadyTrigger>,
    deferred: VecDeque<ReadyTrigger>,
    open: bool,
}

impl TriggerInbox {
    pub(super) fn new(triggers: mpsc::Receiver<ReadyTrigger>) -> Self {
        Self {
            triggers,
            deferred: VecDeque::new(),
            open: true,
        }
    }

    pub(super) async fn next_trigger(&mut self, allow_deferred: bool) -> Option<ReadyTrigger> {
        if allow_deferred && let Some(trigger) = self.deferred.pop_front() {
            return Some(trigger);
        }
        if !self.open {
            if !allow_deferred {
                std::future::pending::<()>().await;
            }
            return None;
        }
        let trigger = self.triggers.recv().await;
        if trigger.is_none() {
            self.open = false;
        }
        trigger
    }

    pub(super) fn handle_trigger(
        &mut self,
        trigger: ReadyTrigger,
        state: &mut ReadyState,
        store: &StoreHandle,
        links: &HostLink,
    ) {
        if !state.agent_enabled {
            let _ = trigger.reply.send(());
            return;
        }
        if let Some(running) = &mut state.running_check {
            if running.share_shared && trigger.source == CheckRequestSource::Shared {
                running.replies.push(trigger.reply);
            } else {
                self.deferred.push_back(trigger);
            }
            return;
        }
        let share_shared = trigger.source == CheckRequestSource::Shared;
        start_check(
            state,
            store,
            links,
            CheckKind::Fresh,
            share_shared,
            vec![trigger.reply],
        );
    }
}
