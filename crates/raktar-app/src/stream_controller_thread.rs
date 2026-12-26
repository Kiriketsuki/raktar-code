//! Thread view and event mapping helpers for the stream controller.

use std::sync::Arc;
use std::time::Instant;

use raktar_client::{ClientError, ThreadAction, ThreadEvent, ThreadView, default_event_classifier};
use raktar_wire::ErrorPayload;
use serde_json::Value;

use super::{EVENT_TYPE_FIELD, StreamAction, ThreadStream, UNKNOWN_EVENT_TYPE};
use crate::route_view::{ItemOverride, ThreadData, ThreadFailure};
use crate::stream_thread_cache::{
    failure_from_client, failure_from_payload, is_authorization_client, is_authorization_payload,
    is_unknown_thread_client, is_unknown_thread_payload, item_from_projection, thread_title,
};

#[derive(Default)]
pub(super) struct ThreadChange {
    pub(super) content_changed: bool,
    pub(super) text_item: Option<Arc<ItemOverride>>,
}

impl ThreadChange {
    pub(super) fn content() -> Self {
        Self {
            content_changed: true,
            text_item: None,
        }
    }
}

pub(super) fn apply_thread_view(
    stream: &mut ThreadStream,
    event: ThreadEvent,
    now: Instant,
    actions: &mut Vec<StreamAction>,
) {
    let view = std::mem::take(&mut stream.view);
    let (view, action) = view.apply(event, now);
    stream.view = view;
    stream.title = thread_title(stream.view.projection());
    map_thread_action(stream, action, actions);
}

pub(super) fn apply_thread_update(
    stream: &mut ThreadStream,
    update: raktar_wire::ThreadUpdate,
    now: Instant,
    actions: &mut Vec<StreamAction>,
) -> ThreadChange {
    stream.retry.reset_item();
    let text_target = update
        .text_chunk
        .as_ref()
        .filter(|_| update.event.is_none())
        .map(|chunk| chunk.target_id.clone());
    let before_cursor = stream.view.cursor();
    let before_projection = stream.view.projection().is_some();
    apply_thread_view(stream, ThreadEvent::Update(update), now, actions);
    if let Some(target_id) = text_target
        && stream.view.projection().is_some() == before_projection
    {
        if let Some(item) = item_from_projection(stream.view.projection(), &target_id) {
            return ThreadChange {
                content_changed: false,
                text_item: Some(Arc::new(ItemOverride {
                    item_id: target_id,
                    item,
                })),
            };
        }
        return ThreadChange::content();
    }
    let content_changed = stream.view.cursor() != before_cursor
        || stream.view.projection().is_some() != before_projection;
    ThreadChange {
        content_changed,
        text_item: None,
    }
}

pub(super) fn unknown_thread_event_type(update: &raktar_wire::ThreadUpdate) -> Option<&str> {
    let event = update.event.as_ref()?;
    let event_type = event
        .get(EVENT_TYPE_FIELD)
        .and_then(Value::as_str)
        .unwrap_or(UNKNOWN_EVENT_TYPE);
    if default_event_classifier(event_type) {
        None
    } else {
        Some(event_type)
    }
}

pub(super) fn apply_thread_error(
    stream: &mut ThreadStream,
    payload: &ErrorPayload,
    now: Instant,
    actions: &mut Vec<StreamAction>,
) {
    let absent = is_unknown_thread_payload(payload);
    let failure = if absent {
        None
    } else {
        Some(failure_from_payload(payload))
    };
    let retry = !absent && !is_authorization_payload(payload);
    apply_thread_failure(stream, absent, failure, retry, now, actions);
}

pub(super) fn apply_thread_failure_client(
    stream: &mut ThreadStream,
    error: &ClientError,
    now: Instant,
    actions: &mut Vec<StreamAction>,
) {
    let absent = is_unknown_thread_client(error);
    let failure = if absent {
        None
    } else {
        Some(failure_from_client(error))
    };
    let retry = !absent && !is_authorization_client(error);
    apply_thread_failure(stream, absent, failure, retry, now, actions);
}

pub(super) fn thread_cache_changed(
    previous: Option<&ThreadData>,
    identity: Option<&str>,
    stream: &ThreadStream,
    view: &ThreadView,
    has_projection: bool,
) -> bool {
    match previous {
        Some(cached) => {
            cached.environment_id.as_deref() != identity
                || cached.thread_id != stream.thread_id
                || cached.phase != view.phase()
                || cached.has_projection != has_projection
                || cached.failure != stream.failure
                || cached.absent != stream.absent
                || cached.title != stream.title
                || cached.note != view.note()
        }
        None => true,
    }
}

fn apply_thread_failure(
    stream: &mut ThreadStream,
    absent: bool,
    failure: Option<ThreadFailure>,
    retry: bool,
    now: Instant,
    actions: &mut Vec<StreamAction>,
) {
    stream.subscription_open = false;
    stream.absent = absent;
    stream.failure = failure;
    if retry {
        stream.retry.schedule(now);
    } else {
        stream.retry.clear();
    }
    apply_thread_view(stream, ThreadEvent::SubscriptionFailed, now, actions);
}

pub(super) fn map_thread_action(
    stream: &mut ThreadStream,
    action: ThreadAction,
    actions: &mut Vec<StreamAction>,
) {
    let thread_id = stream.thread_id.clone();
    match action {
        ThreadAction::None => {}
        ThreadAction::Subscribe {
            cursor,
            stream_text,
        } => {
            stream.subscription_open = true;
            actions.push(StreamAction::SubscribeThread {
                thread_id,
                cursor,
                stream_text,
            });
        }
        ThreadAction::FreshSnapshot { stream_text } => {
            stream.subscription_open = true;
            actions.push(StreamAction::SubscribeThread {
                thread_id,
                cursor: None,
                stream_text,
            });
        }
        ThreadAction::Unsubscribe => {
            stream.subscription_open = false;
            stream.retry.clear();
            actions.push(StreamAction::UnsubscribeThread);
        }
    }
}

pub(super) fn build_thread_data(
    environment_id: Option<String>,
    stream: &ThreadStream,
    revision: u64,
    has_projection: bool,
    projection: Option<Arc<Value>>,
    item_overrides: Option<Arc<crate::thread_data::ItemOverrides>>,
) -> ThreadData {
    ThreadData {
        environment_id,
        thread_id: stream.thread_id.clone(),
        revision,
        phase: stream.view.phase(),
        has_projection,
        failure: stream.failure.clone(),
        absent: stream.absent,
        title: stream.title.clone(),
        note: stream.view.note(),
        projection,
        item_overrides,
    }
}
