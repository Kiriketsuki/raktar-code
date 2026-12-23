//! Share a running ready check between check requests.

use std::collections::VecDeque;

use tokio::sync::{mpsc, oneshot};

use super::{CheckKind, ReadyState, perform_check};
use crate::command_task::CommandHandle;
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

#[derive(Clone, Copy)]
struct CheckSpec {
    kind: CheckKind,
    share_shared: bool,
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

    pub(super) async fn next_trigger(&mut self) -> Option<ReadyTrigger> {
        if let Some(trigger) = self.deferred.pop_front() {
            return Some(trigger);
        }
        if !self.open {
            return None;
        }
        let trigger = self.triggers.recv().await;
        if trigger.is_none() {
            self.open = false;
        }
        trigger
    }

    pub(super) async fn run_scheduled_check(
        &mut self,
        state: &mut ReadyState,
        commands: &CommandHandle,
        store: &StoreHandle,
        links: &HostLink,
        kind: CheckKind,
    ) {
        let mut replies = Vec::new();
        let spec = CheckSpec {
            kind,
            share_shared: false,
        };
        self.run_check(state, commands, store, links, spec, &mut replies)
            .await;
    }

    pub(super) async fn run_request_check(
        &mut self,
        state: &mut ReadyState,
        commands: &CommandHandle,
        store: &StoreHandle,
        links: &HostLink,
        trigger: ReadyTrigger,
    ) {
        let source = trigger.source;
        let mut replies = vec![trigger.reply];
        let spec = CheckSpec {
            kind: CheckKind::Fresh,
            share_shared: source == CheckRequestSource::Shared,
        };
        self.run_check(state, commands, store, links, spec, &mut replies)
            .await;
        for reply in replies {
            // The requester may have dropped its reply receiver.
            let _ = reply.send(());
        }
    }

    async fn run_check(
        &mut self,
        state: &mut ReadyState,
        commands: &CommandHandle,
        store: &StoreHandle,
        links: &HostLink,
        spec: CheckSpec,
        replies: &mut Vec<oneshot::Sender<()>>,
    ) {
        let TriggerInbox {
            triggers,
            deferred,
            open,
        } = self;
        let check = perform_check(state, commands, store, links, spec.kind);
        tokio::pin!(check);
        loop {
            tokio::select! {
                biased;
                trigger = triggers.recv(), if *open => {
                    match trigger {
                        Some(trigger) => route_trigger(trigger, spec, replies, deferred),
                        None => *open = false,
                    }
                }
                _ = &mut check => break,
            }
        }
    }
}

fn route_trigger(
    trigger: ReadyTrigger,
    spec: CheckSpec,
    replies: &mut Vec<oneshot::Sender<()>>,
    deferred: &mut VecDeque<ReadyTrigger>,
) {
    if spec.share_shared && trigger.source == CheckRequestSource::Shared {
        replies.push(trigger.reply);
    } else {
        deferred.push_back(trigger);
    }
}
