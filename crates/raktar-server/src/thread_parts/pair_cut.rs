//! Pure trimming rules for approval request and tool call pairs at page boundaries.

use std::collections::{HashMap, HashSet};

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, RUN_ORDINAL_STRIDE,
    approval_request_row_id, read_activity_item_record,
};
use raktar_messages::{ActivityItemRecord, Value as CoreValue, record_field};

use super::ThreadPartsError;
use crate::logging::COMPONENT;
use crate::store_task::StoreHandle;

const FIELD_TOOL_ITEM_ID: &str = "tool_item_id";
/// Maximum primary-key item reads per page when resolving split approval pairs.
pub(crate) const MAX_PAIR_LOOKUP_READS: usize = 64;
/// Same lookup bound in u32 for store range queries on approval requests.
pub(crate) const MAX_PAIR_LOOKUP_READS_U32: u32 = 64;

/// Link metadata kept for one older item during pair cut checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PairLink {
    pub(crate) item_id: String,
    pub(crate) tool_item_id: Option<String>,
}

impl PairLink {
    pub(crate) fn from_item(item: &ActivityItemRecord) -> Self {
        Self {
            item_id: item.item_id.clone(),
            tool_item_id: request_tool_item_id(item).map(str::to_string),
        }
    }
}

/// Return the trimmed target tool item identifier for an approval request.
pub(crate) fn request_tool_item_id(item: &ActivityItemRecord) -> Option<&str> {
    if item.item_type != ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST {
        return None;
    }
    match record_field(&item.body, FIELD_TOOL_ITEM_ID) {
        Ok(CoreValue::Text(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        Ok(_) | Err(_) => None,
    }
}

/// Return how many oldest items to drop so no pair stays split.
/// Return zero when trimming would empty the page.
pub(crate) fn cut_prefix_len(page_items: &[ActivityItemRecord], older_links: &[PairLink]) -> usize {
    if page_items.is_empty() || older_links.is_empty() {
        return 0;
    }
    let mut page_index: HashMap<&str, usize> = HashMap::with_capacity(page_items.len());
    let mut requests_by_target: HashMap<&str, usize> = HashMap::new();
    for (index, item) in page_items.iter().enumerate() {
        page_index.insert(item.item_id.as_str(), index);
        if let Some(target_id) = request_tool_item_id(item) {
            // Ascending iteration keeps the highest request index per target.
            requests_by_target.insert(target_id, index);
        }
    }
    let mut next_cut = 0_usize;
    for link in older_links {
        next_cut = advance_cut(
            next_cut,
            link.item_id.as_str(),
            link.tool_item_id.as_deref(),
            &page_index,
            &requests_by_target,
        );
    }
    // Propagate cuts across dropped items until the boundary stops moving.
    let mut moved = 0_usize;
    while moved < next_cut {
        if next_cut >= page_items.len() {
            return 0;
        }
        let Some(item) = page_items.get(moved) else {
            break;
        };
        next_cut = advance_cut(
            next_cut,
            item.item_id.as_str(),
            request_tool_item_id(item),
            &page_index,
            &requests_by_target,
        );
        moved = moved.saturating_add(1);
    }
    if next_cut >= page_items.len() {
        0
    } else {
        next_cut
    }
}

fn advance_cut(
    current: usize,
    item_id: &str,
    tool_item_id: Option<&str>,
    page_index: &HashMap<&str, usize>,
    requests_by_target: &HashMap<&str, usize>,
) -> usize {
    let mut next_cut = current;
    if let Some(&request_idx) = requests_by_target.get(item_id) {
        next_cut = next_cut.max(request_idx.saturating_add(1));
    }
    if let Some(&target_idx) = tool_item_id.and_then(|target_id| page_index.get(target_id)) {
        next_cut = next_cut.max(target_idx.saturating_add(1));
    }
    next_cut
}

/// Base ordinal of the run band that contains one item ordinal.
pub(crate) fn run_ordinal_base(ordinal: u64) -> u64 {
    ordinal - (ordinal % RUN_ORDINAL_STRIDE)
}

/// Target tool item ids referenced by on-page requests in `cut_run_id` that are missing from the page.
/// Ordered newest request first and deduplicated.
pub(crate) fn missing_on_page_targets<'a>(
    page_items: &'a [ActivityItemRecord],
    cut_run_id: &str,
) -> Vec<&'a str> {
    let on_page_ids: HashSet<&str> = page_items
        .iter()
        .map(|item| item.item_id.as_str())
        .collect();
    let mut seen = HashSet::new();
    let mut missing = Vec::new();
    for item in page_items.iter().rev() {
        if item.run_id.as_deref() != Some(cut_run_id) {
            continue;
        }
        if let Some(target) = request_tool_item_id(item)
            && !on_page_ids.contains(target)
            && seen.insert(target)
        {
            missing.push(target);
        }
    }
    missing
}

/// Links for older items of `cut_run_id` already present in an in-memory item slice.
pub(crate) fn older_cut_run_links(
    items: &[ActivityItemRecord],
    older_count: usize,
    cut_run_id: &str,
) -> Vec<PairLink> {
    items
        .get(..older_count)
        .unwrap_or_default()
        .iter()
        .filter(|item| item.run_id.as_deref() == Some(cut_run_id))
        .map(PairLink::from_item)
        .collect()
}

/// Drop the shortest prefix that removes every split approval pair.
/// Leave the page unchanged when trimming would drop every item.
pub(crate) fn trim_cut_pairs(
    mut page_items: Vec<ActivityItemRecord>,
    older_links: &[PairLink],
) -> Vec<ActivityItemRecord> {
    let cut = cut_prefix_len(&page_items, older_links);
    if cut == 0 || cut >= page_items.len() {
        return page_items;
    }
    page_items.split_off(cut)
}

/// Inputs for bounded primary-key lookups of split approval pairs in one cut run.
pub(crate) struct CutRunLookup<'a> {
    pub(crate) thread_id: &'a str,
    pub(crate) cut_run_id: &'a str,
    pub(crate) oldest_ordinal: u64,
    pub(crate) page_items: &'a [ActivityItemRecord],
    pub(crate) loaded_older: &'a [ActivityItemRecord],
    pub(crate) approval_places: &'a [(String, i64)],
}

pub(crate) fn log_pair_lookup_failure(thread_id: &str, error_tag: &'static str) {
    tracing::warn!(
        component = COMPONENT,
        event = "history_pair_lookup_failed",
        thread_id = thread_id,
        error_tag = error_tag,
        message = "pair lookup failed and page stayed untrimmed"
    );
}

/// Resolve older pair links for the cut run using bounded primary-key lookups.
/// Missing calls for on-page requests run first within the shared read limit.
/// Return None on any lookup failure so the caller keeps the untrimmed page.
pub(crate) async fn resolve_cut_run_links(
    store: &StoreHandle,
    input: &CutRunLookup<'_>,
) -> Option<Vec<PairLink>> {
    let (mut links, mut known_ids) = seed_known_links(input);
    let mut remaining = MAX_PAIR_LOOKUP_READS;
    if !fetch_missing_calls(store, input, &mut links, &mut known_ids, &mut remaining).await {
        return None;
    }
    if !fetch_older_requests(store, input, &mut links, &mut known_ids, &mut remaining).await {
        return None;
    }
    Some(links)
}

fn seed_known_links(input: &CutRunLookup<'_>) -> (Vec<PairLink>, HashSet<String>) {
    let mut known_ids: HashSet<String> = input
        .page_items
        .iter()
        .map(|item| item.item_id.clone())
        .collect();
    let mut links = Vec::new();
    for item in input.loaded_older {
        if item.run_id.as_deref() == Some(input.cut_run_id) {
            known_ids.insert(item.item_id.clone());
            links.push(PairLink::from_item(item));
        }
    }
    (links, known_ids)
}

async fn fetch_older_requests(
    store: &StoreHandle,
    input: &CutRunLookup<'_>,
    links: &mut Vec<PairLink>,
    known_ids: &mut HashSet<String>,
    remaining: &mut usize,
) -> bool {
    let Ok(run_base) = i64::try_from(run_ordinal_base(input.oldest_ordinal)) else {
        return false;
    };
    let Ok(oldest_place) = i64::try_from(input.oldest_ordinal) else {
        return false;
    };
    for (request_id, place) in input.approval_places {
        if *place >= oldest_place {
            continue;
        }
        if *place < run_base {
            break;
        }
        let row_key = approval_request_row_id(request_id);
        if known_ids.contains(&row_key) {
            continue;
        }
        if *remaining == 0 {
            break;
        }
        *remaining = remaining.saturating_sub(1);
        let Some(found) = read_older_cut_item(store, input, &row_key).await else {
            return false;
        };
        if let Some(item) = found {
            known_ids.insert(item.item_id.clone());
            links.push(PairLink::from_item(&item));
        }
    }
    true
}

async fn fetch_missing_calls(
    store: &StoreHandle,
    input: &CutRunLookup<'_>,
    links: &mut Vec<PairLink>,
    known_ids: &mut HashSet<String>,
    remaining: &mut usize,
) -> bool {
    let targets = missing_on_page_targets(input.page_items, input.cut_run_id);
    for target_id in targets {
        if known_ids.contains(target_id) {
            continue;
        }
        if *remaining == 0 {
            break;
        }
        *remaining = remaining.saturating_sub(1);
        let Some(found) = read_older_cut_item(store, input, target_id).await else {
            return false;
        };
        if let Some(item) = found {
            known_ids.insert(item.item_id.clone());
            links.push(PairLink::from_item(&item));
        }
    }
    true
}

async fn read_older_cut_item(
    store: &StoreHandle,
    input: &CutRunLookup<'_>,
    key: &str,
) -> Option<Option<ActivityItemRecord>> {
    let row_text = match store.read_model_row(ACTIVITY_ITEM_RECORD_KIND, key).await {
        Ok(text) => text,
        Err(error) => {
            log_pair_lookup_failure(input.thread_id, error.tag());
            return None;
        }
    };
    let Some(text) = row_text else {
        return Some(None);
    };
    let item = match read_activity_item_record(&text) {
        Ok(item) => item,
        Err(_) => {
            log_pair_lookup_failure(input.thread_id, ThreadPartsError::Decode.tag());
            return None;
        }
    };
    let matches = item.thread_id == input.thread_id
        && item.run_id.as_deref() == Some(input.cut_run_id)
        && item.ordinal < input.oldest_ordinal;
    Some(matches.then_some(item))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_item(
        item_id: &str,
        ordinal: u64,
        item_type: &str,
        body: CoreValue,
    ) -> ActivityItemRecord {
        ActivityItemRecord {
            item_id: item_id.to_string(),
            thread_id: "thread-1".to_string(),
            run_id: Some("run-1".to_string()),
            attempt_id: None,
            ordinal,
            item_type: item_type.to_string(),
            status: "completed".to_string(),
            body,
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    fn body_with_tool_id(tool_item_id: &str) -> CoreValue {
        CoreValue::Record(vec![(
            FIELD_TOOL_ITEM_ID.to_string(),
            CoreValue::Text(tool_item_id.to_string()),
        )])
    }

    fn empty_body() -> CoreValue {
        CoreValue::Record(Vec::new())
    }

    fn approval(item_id: &str, ordinal: u64, tool_item_id: &str) -> ActivityItemRecord {
        make_item(
            item_id,
            ordinal,
            ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
            body_with_tool_id(tool_item_id),
        )
    }

    fn tool_call(item_id: &str, ordinal: u64) -> ActivityItemRecord {
        make_item(item_id, ordinal, "tool_call", empty_body())
    }

    fn other(item_id: &str, ordinal: u64) -> ActivityItemRecord {
        make_item(item_id, ordinal, "message", empty_body())
    }

    fn links(items: &[ActivityItemRecord]) -> Vec<PairLink> {
        items.iter().map(PairLink::from_item).collect()
    }

    fn ids(items: &[ActivityItemRecord]) -> Vec<&str> {
        items.iter().map(|item| item.item_id.as_str()).collect()
    }

    #[test]
    fn request_before_call_trims_call_and_older() {
        let older = vec![approval("r1", 1, "t1")];
        let page = vec![other("a", 2), tool_call("t1", 3), other("b", 4)];
        let older_links = links(&older);
        assert_eq!(cut_prefix_len(&page, &older_links), 2);
        assert_eq!(ids(&trim_cut_pairs(page, &older_links)), vec!["b"]);
    }

    #[test]
    fn call_before_request_trims_request_and_older() {
        let older = vec![tool_call("t1", 1)];
        let page = vec![other("a", 2), approval("r1", 3, "t1"), other("b", 4)];
        let older_links = links(&older);
        assert_eq!(cut_prefix_len(&page, &older_links), 2);
        assert_eq!(ids(&trim_cut_pairs(page, &older_links)), vec!["b"]);
    }

    #[test]
    fn rows_between_request_and_call_are_trimmed_in_both_orders() {
        let older_req = vec![other("u0", 1), approval("r1", 2, "t1"), other("u1", 3)];
        let page_call = vec![other("u2", 4), tool_call("t1", 5), other("u3", 6)];
        let req_links = links(&older_req);
        assert_eq!(cut_prefix_len(&page_call, &req_links), 2);
        assert_eq!(ids(&trim_cut_pairs(page_call, &req_links)), vec!["u3"]);

        let older_call = vec![other("u0", 1), tool_call("t1", 2), other("u1", 3)];
        let page_req = vec![other("u2", 4), approval("r1", 5, "t1"), other("u3", 6)];
        let call_links = links(&older_call);
        assert_eq!(cut_prefix_len(&page_req, &call_links), 2);
        assert_eq!(ids(&trim_cut_pairs(page_req, &call_links)), vec!["u3"]);
    }

    #[test]
    fn two_pairs_crossing_immediately_are_both_trimmed() {
        let older_reqs = vec![approval("r1", 1, "t1"), approval("r2", 2, "t2")];
        let page_calls = vec![tool_call("t1", 3), tool_call("t2", 4), other("tail", 5)];
        let req_links = links(&older_reqs);
        assert_eq!(cut_prefix_len(&page_calls, &req_links), 2);
        assert_eq!(ids(&trim_cut_pairs(page_calls, &req_links)), vec!["tail"]);

        let older_calls = vec![tool_call("t1", 1), tool_call("t2", 2)];
        let page_reqs = vec![
            approval("r1", 3, "t1"),
            approval("r2", 4, "t2"),
            other("tail", 5),
        ];
        let call_links = links(&older_calls);
        assert_eq!(cut_prefix_len(&page_reqs, &call_links), 2);
        assert_eq!(ids(&trim_cut_pairs(page_reqs, &call_links)), vec!["tail"]);
    }

    #[test]
    fn chained_crossing_pairs_propagate_same_direction() {
        let older_req = vec![approval("r1", 1, "t1")];
        let page_req_chain = vec![
            approval("r2", 2, "t2"),
            tool_call("t1", 3),
            tool_call("t2", 4),
            other("tail", 5),
        ];
        let req_links = links(&older_req);
        assert_eq!(cut_prefix_len(&page_req_chain, &req_links), 3);
        assert_eq!(
            ids(&trim_cut_pairs(page_req_chain, &req_links)),
            vec!["tail"]
        );

        let older_call = vec![tool_call("t1", 1)];
        let page_call_chain = vec![
            tool_call("t2", 2),
            approval("r1", 3, "t1"),
            approval("r2", 4, "t2"),
            other("tail", 5),
        ];
        let call_links = links(&older_call);
        assert_eq!(cut_prefix_len(&page_call_chain, &call_links), 3);
        assert_eq!(
            ids(&trim_cut_pairs(page_call_chain, &call_links)),
            vec!["tail"]
        );
    }

    #[test]
    fn chained_crossing_pairs_propagate_mixed_direction() {
        let req_links = links(&[approval("r1", 1, "t1")]);
        let page_mixed_one = vec![
            tool_call("t2", 2),
            tool_call("t1", 3),
            approval("r2", 4, "t2"),
            other("tail", 5),
        ];
        assert_eq!(cut_prefix_len(&page_mixed_one, &req_links), 3);
        assert_eq!(
            ids(&trim_cut_pairs(page_mixed_one, &req_links)),
            vec!["tail"]
        );

        let call_links = links(&[tool_call("t1", 1)]);
        let page_mixed_two = vec![
            approval("r2", 2, "t2"),
            approval("r1", 3, "t1"),
            tool_call("t2", 4),
            other("tail", 5),
        ];
        assert_eq!(cut_prefix_len(&page_mixed_two, &call_links), 3);
        assert_eq!(
            ids(&trim_cut_pairs(page_mixed_two, &call_links)),
            vec!["tail"]
        );
    }

    #[test]
    fn two_requests_targeting_same_call_one_older_one_on_page() {
        let older = vec![approval("r1", 1, "t1")];
        let page = vec![
            other("u0", 2),
            tool_call("t1", 3),
            approval("r2", 4, "t1"),
            other("tail", 5),
        ];
        let older_links = links(&older);
        assert_eq!(cut_prefix_len(&page, &older_links), 3);
        assert_eq!(ids(&trim_cut_pairs(page, &older_links)), vec!["tail"]);
    }

    #[test]
    fn two_requests_targeting_same_call_both_on_page() {
        let older = vec![tool_call("t1", 1)];
        let page = vec![
            other("u0", 2),
            approval("r1", 3, "t1"),
            other("u1", 4),
            approval("r2", 5, "t1"),
            other("tail", 6),
        ];
        let older_links = links(&older);
        assert_eq!(cut_prefix_len(&page, &older_links), 4);
        assert_eq!(ids(&trim_cut_pairs(page, &older_links)), vec!["tail"]);
    }

    #[test]
    fn pair_larger_than_page_keeps_page_unchanged() {
        let older_req = vec![approval("r1", 1, "t1")];
        let page_direct_call = vec![other("u0", 2), tool_call("t1", 3)];
        let req_links = links(&older_req);
        assert_eq!(cut_prefix_len(&page_direct_call, &req_links), 0);
        assert_eq!(
            ids(&trim_cut_pairs(page_direct_call, &req_links)),
            vec!["u0", "t1"]
        );

        let older_call = vec![tool_call("t1", 1)];
        let page_direct_req = vec![other("u0", 2), approval("r1", 3, "t1")];
        let call_links = links(&older_call);
        assert_eq!(cut_prefix_len(&page_direct_req, &call_links), 0);
        assert_eq!(
            ids(&trim_cut_pairs(page_direct_req, &call_links)),
            vec!["u0", "r1"]
        );

        let page_chain = vec![
            approval("r2", 2, "t2"),
            tool_call("t1", 3),
            tool_call("t2", 4),
        ];
        assert_eq!(cut_prefix_len(&page_chain, &req_links), 0);
        assert_eq!(
            ids(&trim_cut_pairs(page_chain, &req_links)),
            vec!["r2", "t1", "t2"]
        );
    }

    #[test]
    fn request_without_valid_tool_item_id_is_ignored() {
        let missing = make_item(
            "r-missing",
            1,
            ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
            empty_body(),
        );
        let empty = approval("r-empty", 2, "");
        let blank = approval("r-blank", 3, "   \t\n ");
        let non_text = make_item(
            "r-num",
            4,
            ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST,
            CoreValue::Record(vec![(FIELD_TOOL_ITEM_ID.to_string(), CoreValue::U64(42))]),
        );
        let padded = approval("r-pad", 5, "  t1  ");

        assert_eq!(request_tool_item_id(&missing), None);
        assert_eq!(request_tool_item_id(&empty), None);
        assert_eq!(request_tool_item_id(&blank), None);
        assert_eq!(request_tool_item_id(&non_text), None);
        assert_eq!(request_tool_item_id(&padded), Some("t1"));

        let older_links = links(&[missing, empty, blank, non_text]);
        let page = vec![tool_call("t1", 6), other("tail", 7)];
        assert_eq!(cut_prefix_len(&page, &older_links), 0);
        assert_eq!(ids(&trim_cut_pairs(page, &older_links)), vec!["t1", "tail"]);
    }

    #[test]
    fn request_with_unknown_tool_item_id_is_not_cut() {
        let older_unrelated = links(&[other("u0", 1)]);
        let page_only_unknown = vec![approval("r-unknown", 2, "missing"), other("tail", 3)];
        assert_eq!(cut_prefix_len(&page_only_unknown, &older_unrelated), 0);
        assert_eq!(
            ids(&trim_cut_pairs(page_only_unknown, &older_unrelated)),
            vec!["r-unknown", "tail"]
        );

        let older_cut = links(&[approval("r1", 1, "t1")]);
        let page_with_cut = vec![
            approval("r-unknown", 2, "missing"),
            tool_call("t1", 3),
            other("tail", 4),
        ];
        assert_eq!(cut_prefix_len(&page_with_cut, &older_cut), 2);
        assert_eq!(
            ids(&trim_cut_pairs(page_with_cut, &older_cut)),
            vec!["tail"]
        );
    }

    #[test]
    fn non_approval_items_with_tool_item_id_field_are_ignored() {
        let fake_older = make_item("m1", 1, "message", body_with_tool_id("t1"));
        assert_eq!(request_tool_item_id(&fake_older), None);
        let older_links = links(&[fake_older]);
        let page = vec![tool_call("t1", 2), other("tail", 3)];
        assert_eq!(cut_prefix_len(&page, &older_links), 0);
        assert_eq!(ids(&trim_cut_pairs(page, &older_links)), vec!["t1", "tail"]);

        let older_call = links(&[tool_call("t1", 1)]);
        let fake_on_page = make_item("m2", 2, "tool_call", body_with_tool_id("t1"));
        let page_fake = vec![fake_on_page, other("tail", 3)];
        assert_eq!(cut_prefix_len(&page_fake, &older_call), 0);
        assert_eq!(
            ids(&trim_cut_pairs(page_fake, &older_call)),
            vec!["m2", "tail"]
        );
    }

    #[test]
    fn empty_page_or_empty_older_items_returns_zero() {
        let older_links = links(&[approval("r1", 1, "t1")]);
        assert_eq!(cut_prefix_len(&[], &older_links), 0);
        assert!(trim_cut_pairs(Vec::new(), &older_links).is_empty());

        let page = vec![tool_call("t1", 2), other("tail", 3)];
        assert_eq!(cut_prefix_len(&page, &[]), 0);
        assert_eq!(ids(&trim_cut_pairs(page, &[])), vec!["t1", "tail"]);

        assert_eq!(cut_prefix_len(&[], &[]), 0);
    }

    #[test]
    fn complete_pair_on_page_stays_unchanged() {
        let older_links = links(&[other("u0", 1)]);
        let req_first = vec![
            approval("r1", 2, "t1"),
            tool_call("t1", 3),
            other("tail", 4),
        ];
        assert_eq!(cut_prefix_len(&req_first, &older_links), 0);
        assert_eq!(
            ids(&trim_cut_pairs(req_first, &older_links)),
            vec!["r1", "t1", "tail"]
        );

        let call_first = vec![
            tool_call("t1", 2),
            approval("r1", 3, "t1"),
            other("tail", 4),
        ];
        assert_eq!(cut_prefix_len(&call_first, &older_links), 0);
        assert_eq!(
            ids(&trim_cut_pairs(call_first, &older_links)),
            vec!["t1", "r1", "tail"]
        );
    }
}
