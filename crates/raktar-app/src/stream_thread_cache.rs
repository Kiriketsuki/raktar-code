//! Helpers that keep a streamed text part out of whole thread copies.

use std::sync::Arc;

use raktar_client::{ClientError, ClientErrorKind};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::Value;

use crate::catalog_adapter::TITLE_FIELD;
use crate::route_view::{ItemOverride, ItemOverrides, ThreadData, ThreadFailure};
use crate::thread_data::{HAS_OLDER_ITEMS_FIELD, OLDER_PAGE_TOKEN_FIELD};

const ITEMS_FIELD: &str = "items";
const ITEM_ID_FIELD: &str = "item_id";
const PROJECTION_THREAD_FIELD: &str = "thread";
const DETAILS_REASON_FIELD: &str = "reason";
const UNKNOWN_THREAD_REASON: &str = "unknown-thread";

pub(crate) fn item_from_projection(projection: Option<&Value>, target_id: &str) -> Option<Value> {
    projection?
        .get(ITEMS_FIELD)?
        .as_array()?
        .iter()
        .find(|item| item.get(ITEM_ID_FIELD).and_then(Value::as_str) == Some(target_id))
        .cloned()
}

pub(crate) fn same_override(
    left: Option<&Arc<ItemOverrides>>,
    right: Option<&Arc<ItemOverrides>>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        _ => false,
    }
}

pub(crate) fn next_item_overrides(
    previous: Option<&ThreadData>,
    content_changed: bool,
    text_item: Option<Arc<ItemOverride>>,
) -> Option<Arc<ItemOverrides>> {
    if content_changed {
        return None;
    }
    match text_item {
        Some(item) => {
            let mut next = previous
                .and_then(|cached| cached.item_overrides.as_ref())
                .map(|overrides| (**overrides).clone())
                .unwrap_or_default();
            next.insert(item);
            Some(Arc::new(next))
        }
        None => previous.and_then(|cached| cached.item_overrides.clone()),
    }
}

pub(crate) fn next_projection(
    previous: Option<&ThreadData>,
    projection: Option<&Value>,
    content_changed: bool,
    copies: &mut u64,
) -> Option<Arc<Value>> {
    if content_changed {
        return projection.map(|value| {
            *copies = copies.saturating_add(1);
            Arc::new(value.clone())
        });
    }
    let previous_projection = previous.and_then(|cached| cached.projection.clone());
    match (previous_projection, projection) {
        (Some(arc), Some(_)) => Some(arc),
        (None, Some(value)) => {
            *copies = copies.saturating_add(1);
            Some(Arc::new(value.clone()))
        }
        _ => None,
    }
}

pub(crate) fn is_unknown_thread_payload(payload: &ErrorPayload) -> bool {
    payload.tag == ErrorTag::NotFound
        && payload
            .details
            .as_ref()
            .and_then(|details| details.get(DETAILS_REASON_FIELD))
            .and_then(Value::as_str)
            == Some(UNKNOWN_THREAD_REASON)
}

pub(crate) fn is_authorization_payload(payload: &ErrorPayload) -> bool {
    matches!(
        payload.tag,
        ErrorTag::ScopeDenied | ErrorTag::Unauthenticated
    )
}

pub(crate) fn is_unknown_thread_client(error: &ClientError) -> bool {
    matches!(error.kind(), ClientErrorKind::Server(p) if is_unknown_thread_payload(p))
}

pub(crate) fn is_authorization_client(error: &ClientError) -> bool {
    matches!(error.kind(), ClientErrorKind::Server(p) if is_authorization_payload(p))
}

pub(crate) fn failure_from_payload(payload: &ErrorPayload) -> ThreadFailure {
    let cause = if payload.message.trim().is_empty() {
        payload.tag.as_str().to_string()
    } else {
        payload.message.clone()
    };
    ThreadFailure { cause }
}

pub(crate) fn failure_from_client(error: &ClientError) -> ThreadFailure {
    let cause = if error.message().trim().is_empty() {
        error.tag().to_string()
    } else {
        error.message().to_string()
    };
    ThreadFailure { cause }
}

pub(crate) fn stamp_snapshot_history(snapshot: &mut raktar_wire::ThreadSnapshot) {
    let Some(object) = snapshot.projection.as_object_mut() else {
        return;
    };
    if let Some(has_older) = snapshot.has_older_items {
        object.insert(HAS_OLDER_ITEMS_FIELD.to_string(), Value::Bool(has_older));
    }
    let token_value = match snapshot.older_page_token.clone() {
        Some(token) => Value::String(token),
        None => Value::Null,
    };
    object.insert(OLDER_PAGE_TOKEN_FIELD.to_string(), token_value);
}

pub(crate) fn thread_title(projection: Option<&Value>) -> Option<String> {
    projection
        .and_then(|value| value.get(PROJECTION_THREAD_FIELD))
        .and_then(|thread| thread.get(TITLE_FIELD))
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty())
        .map(str::to_string)
}
