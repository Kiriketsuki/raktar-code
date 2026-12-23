//! Helpers that keep a streamed text part out of whole thread copies.

use std::sync::Arc;

use serde_json::Value;

use crate::route_view::{ItemOverride, ThreadData};

const ITEMS_FIELD: &str = "items";
const ITEM_ID_FIELD: &str = "item_id";

pub(crate) fn item_from_projection(projection: Option<&Value>, target_id: &str) -> Option<Value> {
    projection?
        .get(ITEMS_FIELD)?
        .as_array()?
        .iter()
        .find(|item| item.get(ITEM_ID_FIELD).and_then(Value::as_str) == Some(target_id))
        .cloned()
}

pub(crate) fn same_override(
    left: Option<&Arc<ItemOverride>>,
    right: Option<&Arc<ItemOverride>>,
) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        _ => false,
    }
}

pub(crate) fn next_item_override(
    previous: Option<&ThreadData>,
    content_changed: bool,
    text_item: Option<Arc<ItemOverride>>,
) -> Option<Arc<ItemOverride>> {
    if content_changed {
        None
    } else if text_item.is_some() {
        text_item
    } else {
        previous.and_then(|cached| cached.item_override.clone())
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
