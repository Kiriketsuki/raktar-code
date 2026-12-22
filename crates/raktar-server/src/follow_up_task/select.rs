use raktar_core::{ActionQueue, QueuedAction, next_eligible_action};

pub(super) fn select_eligible(
    mut queue: ActionQueue,
    now_ms: i64,
) -> (ActionQueue, Option<QueuedAction>) {
    let mut threads: Vec<String> = Vec::new();
    for action in queue.actions() {
        if !threads.contains(&action.thread_id) {
            threads.push(action.thread_id.clone());
        }
    }
    let mut best: Option<QueuedAction> = None;
    for thread_id in threads {
        let (next_state, candidate) = next_eligible_action(queue, &thread_id, now_ms);
        queue = next_state;
        if let Some(candidate) = candidate {
            let replace = match &best {
                Some(current) => action_order_key(&candidate) < action_order_key(current),
                None => true,
            };
            if replace {
                best = Some(candidate);
            }
        }
    }
    (queue, best)
}

fn action_order_key(action: &QueuedAction) -> (i64, &str) {
    (action.created_at_ms, action.action_id.as_str())
}

pub(super) fn next_wait_ms(queue: &ActionQueue, now_ms: i64) -> Option<i64> {
    queue
        .actions()
        .iter()
        .filter(|action| {
            action.status == raktar_messages::ActionStatus::Pending
                && action.available_at_ms > now_ms
        })
        .map(|action| action.available_at_ms.saturating_sub(now_ms))
        .min()
}
