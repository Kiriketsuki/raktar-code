//! Read functions for one thread projection and its history pages. Issue #176 interface.

use std::collections::{HashMap, HashSet};

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_NOTICE, APPROVAL_REQUEST_RECORD_KIND,
    ATTEMPT_RECORD_KIND, MESSAGE_MAKER_USER, PENDING_REQUEST_MARK_RECORD_KIND, RUN_RECORD_KIND,
    THREAD_CAPABILITIES_RECORD_KIND, THREAD_RECORD_KIND, THREAD_STATUS_CANCELLED,
    THREAD_STATUS_QUEUED, ThreadRecord, read_activity_item_record, read_approval_request_record,
    read_attempt_record, read_run_record, read_thread_capabilities_record, read_thread_record,
    recovery_notice_item_id,
};
use raktar_messages::{
    APPROVAL_REQUEST_STATE_PENDING, ActivityItemRecord, ApprovalRequestRecord, AttemptRecord,
    CapabilityReport, RunRecord, ToValue, Value as CoreValue, record_field,
};
use raktar_store::ReadModelRow;
use serde::ser::{Error as SerdeError, SerializeStruct};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Number, Value as JsonValue};

use crate::store_task::{StoreHandle, StoreTaskError};

pub(crate) mod pair_cut;

use pair_cut::{PAIR_LOOKAHEAD_ITEMS, PairLink, trim_cut_pairs};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadPartsError {
    Store(StoreTaskError),
    Decode,
    Encode,
    UnknownThread,
    InvalidPageToken,
}

impl ThreadPartsError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Store(error) => error.tag(),
            Self::Decode => "thread-parts-decode-failed",
            Self::Encode => "thread-parts-encode-failed",
            Self::UnknownThread => "unknown-thread",
            Self::InvalidPageToken => "invalid-cursor",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Store(error) => error.message(),
            Self::Decode => "stored thread part could not be decoded",
            Self::Encode => "thread item could not be encoded",
            Self::UnknownThread => "the thread was not found",
            Self::InvalidPageToken => "the older page token is not valid",
        }
    }
}

/// Opaque thread history page token owned by this lane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PageToken(String);

impl PageToken {
    pub fn from_ordinal(ordinal: u64) -> Self {
        Self(ordinal.to_string())
    }

    pub fn from_text(text: &str) -> Result<Self, ThreadPartsError> {
        if !text.bytes().all(|byte| byte.is_ascii_digit()) || text.is_empty() {
            return Err(ThreadPartsError::InvalidPageToken);
        }
        text.parse::<u64>()
            .map_err(|_| ThreadPartsError::InvalidPageToken)?;
        Ok(Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    fn ordinal(&self) -> Result<u64, ThreadPartsError> {
        self.0
            .parse::<u64>()
            .map_err(|_| ThreadPartsError::InvalidPageToken)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadProjection {
    pub thread: ThreadRecord,
    pub runs: Vec<RunRecord>,
    pub attempts: Vec<AttemptRecord>,
    pub pending_requests: Vec<ApprovalRequestRecord>,
    pub items: Vec<ActivityItemRecord>,
    pub has_older_items: bool,
    pub older_page_token: Option<PageToken>,
    pub position: u64,
    pub capability_report: Option<CapabilityReport>,
}

impl Serialize for ThreadProjection {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let thread = thread_record_json(&self.thread)
            .map_err(|_| <S::Error as SerdeError>::custom("thread record encode failed"))?;
        let runs = runs_json(&self.runs, &self.attempts)
            .map_err(|_| <S::Error as SerdeError>::custom("thread runs encode failed"))?;
        let pending_requests = records_json(&self.pending_requests)
            .map_err(|_| <S::Error as SerdeError>::custom("pending requests encode failed"))?;
        let items = items_json(&self.items)
            .map_err(|_| <S::Error as SerdeError>::custom("thread items encode failed"))?;
        let field_count = if self.capability_report.is_some() {
            8
        } else {
            7
        };
        let mut state = serializer.serialize_struct("ThreadProjection", field_count)?;
        state.serialize_field("thread", &thread)?;
        state.serialize_field("runs", &runs)?;
        state.serialize_field("pending_requests", &pending_requests)?;
        state.serialize_field("items", &items)?;
        state.serialize_field("has_older_items", &self.has_older_items)?;
        state.serialize_field("older_page_token", &self.older_page_token)?;
        state.serialize_field("position", &self.position)?;
        if let Some(report) = &self.capability_report {
            let report_json = record_json(report)
                .map_err(|_| <S::Error as SerdeError>::custom("capability report encode failed"))?;
            state.serialize_field("capability_report", &report_json)?;
        }
        state.end()
    }
}

fn thread_record_json(record: &ThreadRecord) -> Result<JsonValue, ThreadPartsError> {
    record_json(record)
}

fn record_json<T: ToValue>(record: &T) -> Result<JsonValue, ThreadPartsError> {
    core_value_json(&record.to_value())
}

fn records_json<T: ToValue>(records: &[T]) -> Result<Vec<JsonValue>, ThreadPartsError> {
    let mut values = Vec::with_capacity(records.len());
    for record in records {
        values.push(record_json(record)?);
    }
    Ok(values)
}

fn runs_json(
    runs: &[RunRecord],
    attempts: &[AttemptRecord],
) -> Result<Vec<JsonValue>, ThreadPartsError> {
    let mut attempts_by_run: HashMap<&str, Vec<&AttemptRecord>> = HashMap::new();
    for attempt in attempts {
        attempts_by_run
            .entry(attempt.run_id.as_str())
            .or_default()
            .push(attempt);
    }
    let mut values = Vec::with_capacity(runs.len());
    for run in runs {
        let mut value = record_json(run)?;
        let mut run_attempts = attempts_by_run
            .remove(run.run_id.as_str())
            .unwrap_or_default();
        run_attempts.sort_by_key(|attempt| attempt.ordinal);
        let attempt_values = run_attempts
            .iter()
            .map(|attempt| record_json(*attempt))
            .collect::<Result<Vec<JsonValue>, ThreadPartsError>>()?;
        let Some(object) = value.as_object_mut() else {
            return Err(ThreadPartsError::Encode);
        };
        object.insert("attempts".to_string(), JsonValue::Array(attempt_values));
        values.push(value);
    }
    Ok(values)
}

fn items_json(items: &[ActivityItemRecord]) -> Result<Vec<JsonValue>, ThreadPartsError> {
    records_json(items)
}

/// JSON of one activity item record. Snapshots and event payloads share this form.
pub fn activity_item_json(item: &ActivityItemRecord) -> Result<JsonValue, ThreadPartsError> {
    core_value_json(&item.to_value())
}

/// JSON of one core value for snapshot records and event payloads.
pub fn core_value_json(value: &CoreValue) -> Result<JsonValue, ThreadPartsError> {
    match value {
        CoreValue::Bool(inner) => Ok(JsonValue::Bool(*inner)),
        CoreValue::I64(inner) => Ok(JsonValue::Number(Number::from(*inner))),
        CoreValue::U64(inner) => Ok(JsonValue::Number(Number::from(*inner))),
        CoreValue::Text(inner) => Ok(JsonValue::String(inner.clone())),
        CoreValue::List(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                values.push(core_value_json(item)?);
            }
            Ok(JsonValue::Array(values))
        }
        CoreValue::Record(fields) => {
            let mut object = Map::new();
            for (name, field) in fields {
                object.insert(name.clone(), core_value_json(field)?);
            }
            Ok(JsonValue::Object(object))
        }
        CoreValue::Variant { tag, value } => {
            let mut object = Map::new();
            object.insert("tag".to_string(), JsonValue::String(tag.clone()));
            object.insert("value".to_string(), core_value_json(value)?);
            Ok(JsonValue::Object(object))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPage {
    pub items: Vec<ActivityItemRecord>,
    pub has_older_items: bool,
    pub next_cursor: Option<PageToken>,
}

impl Serialize for HistoryPage {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let items = items_json(&self.items)
            .map_err(|_| <S::Error as SerdeError>::custom("history items encode failed"))?;
        let mut state = serializer.serialize_struct("HistoryPage", 3)?;
        state.serialize_field("items", &items)?;
        state.serialize_field("next_cursor", &self.next_cursor)?;
        state.serialize_field("has_older_items", &self.has_older_items)?;
        state.end()
    }
}

const FIRST_PAGE_MAX_BYTES: usize = 512 * 1024;
const FIRST_PAGE_MAX_ITEMS: usize = 500;
/// One more item than the first page holds shows that older items exist.
pub const FIRST_PAGE_ROW_READ_LIMIT: u32 = 501;
const FIRST_PAGE_MAX_PERSON_RUNS: usize = 10;
const FIRST_PAGE_MAX_RUNS: usize = 150;
const FIRST_PAGE_MAX_ITEMS_WITHOUT_PERSON_MESSAGE: usize = 75;
pub(crate) const HISTORY_PAGE_MAX_ITEMS_B198: usize = 1_000;
pub(crate) const HISTORY_PAGE_MAX_PERSON_RUNS_B198: usize = 40;
pub(crate) const HISTORY_PAGE_MAX_RUNS_B198: usize = 300;
pub(crate) const HISTORY_PAGE_MAX_BYTES_B200: usize = 2 * 1024 * 1024;
pub(crate) const HISTORY_PAGE_MAX_ITEMS_WITHOUT_PERSON_MESSAGE_B202: usize = 150;
pub const THREAD_ROW_READ_BATCH: u32 = 1_000;
const MAKER_FIELD: &str = "maker";
const PART_QUERIES: [(&str, Option<u32>); 5] = [
    (RUN_RECORD_KIND, None),
    (ATTEMPT_RECORD_KIND, None),
    (APPROVAL_REQUEST_RECORD_KIND, None),
    (ACTIVITY_ITEM_RECORD_KIND, Some(FIRST_PAGE_ROW_READ_LIMIT)),
    (THREAD_CAPABILITIES_RECORD_KIND, Some(1)),
];

/// Fill the first page of a thread snapshot. Spec 02 B191 and B204 to B208.
pub fn fill_first_page(
    mut projection: ThreadProjection,
) -> Result<ThreadProjection, ThreadPartsError> {
    projection.items.sort_by_key(|item| item.ordinal);
    let kept = select_first_page_items(&projection.items, &projection.runs)?;
    let older_count = projection.items.len().saturating_sub(kept.len());
    let older_links = older_links_from_slice(&projection.items, older_count);
    let final_items = trim_cut_pairs(kept, &older_links);
    let has_older_items = final_items.len() < projection.items.len();
    projection.has_older_items = has_older_items;
    projection.older_page_token = older_page_token(&final_items, has_older_items);
    projection.items = final_items;
    Ok(projection)
}

fn select_first_page_items(
    items: &[ActivityItemRecord],
    runs: &[RunRecord],
) -> Result<Vec<ActivityItemRecord>, ThreadPartsError> {
    let run_starts = run_start_people_for(items, runs);
    let mut kept = Vec::new();
    let mut bytes = 0_usize;
    let mut person_runs = 0_usize;
    let mut run_count = 0_usize;
    for item in items.iter().rev() {
        let size = serialized_size(item)?;
        let fits = kept.is_empty() || bytes.saturating_add(size) <= FIRST_PAGE_MAX_BYTES;
        if !fits || kept.len() >= FIRST_PAGE_MAX_ITEMS {
            break;
        }
        kept.push(item.clone());
        bytes = bytes.saturating_add(size);
        if let Some(person) = run_starts.get(&item.item_id) {
            run_count += 1;
            if *person {
                person_runs += 1;
            }
        }
        if run_count >= FIRST_PAGE_MAX_RUNS || person_runs >= FIRST_PAGE_MAX_PERSON_RUNS {
            break;
        }
    }
    let has_person_start = kept
        .iter()
        .any(|item| run_starts.get(&item.item_id).is_some_and(|person| *person));
    if !has_person_start {
        kept.truncate(FIRST_PAGE_MAX_ITEMS_WITHOUT_PERSON_MESSAGE);
    }
    kept.reverse();
    Ok(kept)
}

fn older_links_from_slice(items: &[ActivityItemRecord], older_count: usize) -> Vec<PairLink> {
    let lookahead_start = older_count.saturating_sub(PAIR_LOOKAHEAD_ITEMS);
    items
        .get(lookahead_start..older_count)
        .unwrap_or_default()
        .iter()
        .map(PairLink::from_item)
        .collect()
}

fn older_page_token(items: &[ActivityItemRecord], has_older_items: bool) -> Option<PageToken> {
    if has_older_items {
        items
            .first()
            .map(|item| PageToken::from_ordinal(item.ordinal))
    } else {
        None
    }
}

fn run_start_people_for(items: &[ActivityItemRecord], runs: &[RunRecord]) -> HashMap<String, bool> {
    let mut starts = HashMap::new();
    for run in runs {
        let start = items
            .iter()
            .find(|item| item.item_id == run.user_message_id);
        starts.insert(
            run.user_message_id.clone(),
            start.is_some_and(is_person_message),
        );
    }
    starts
}

/// Spec 04 Data: a message of a person has maker equal to user.
pub fn is_person_message(item: &ActivityItemRecord) -> bool {
    matches!(
        record_field(&item.body, MAKER_FIELD),
        Ok(CoreValue::Text(text)) if text.as_str() == MESSAGE_MAKER_USER
    )
}

/// Fill one older history page from all items of a thread. Spec 02 B36 and B197 to B203.
pub fn fill_history_page(
    mut items: Vec<ActivityItemRecord>,
    before: &PageToken,
) -> Result<HistoryPage, ThreadPartsError> {
    let cursor = before.ordinal()?;
    items.retain(|item| item.ordinal < cursor);
    items.sort_by_key(|item| item.ordinal);
    let run_starts = item_run_starts(&items);
    fill_older_page(items, &run_starts)
}

fn item_run_starts(items: &[ActivityItemRecord]) -> Vec<Option<bool>> {
    let mut seen_runs = HashSet::new();
    let mut starts = Vec::with_capacity(items.len());
    for item in items {
        let start = match item.run_id.as_deref() {
            Some(run_id) if seen_runs.insert(run_id) => Some(is_person_message(item)),
            _ => None,
        };
        starts.push(start);
    }
    starts
}

fn fill_older_page(
    items: Vec<ActivityItemRecord>,
    run_starts: &[Option<bool>],
) -> Result<HistoryPage, ThreadPartsError> {
    let has_person_start = run_starts.contains(&Some(true));
    let item_limit = history_item_limit(has_person_start);
    let mut kept = Vec::new();
    let mut bytes = 0_usize;
    let mut runs = 0_usize;
    let mut person_runs = 0_usize;
    for (item, run_start) in items.iter().zip(run_starts.iter()).rev() {
        let size = serialized_size(item)?;
        let fits = kept.is_empty() || bytes.saturating_add(size) <= HISTORY_PAGE_MAX_BYTES_B200;
        if !fits || kept.len() >= item_limit {
            break;
        }
        kept.push(item.clone());
        bytes = bytes.saturating_add(size);
        if let Some(person) = run_start {
            runs += 1;
            if *person {
                person_runs += 1;
            }
        }
        let run_bound = has_person_start
            && (runs >= HISTORY_PAGE_MAX_RUNS_B198
                || person_runs >= HISTORY_PAGE_MAX_PERSON_RUNS_B198);
        if run_bound {
            break;
        }
    }
    kept.reverse();
    let older_count = items.len().saturating_sub(kept.len());
    let older_links = older_links_from_slice(&items, older_count);
    let kept = trim_cut_pairs(kept, &older_links);
    let has_older_items = kept.len() < items.len();
    let next_cursor = older_page_token(&kept, has_older_items);
    Ok(HistoryPage {
        items: kept,
        has_older_items,
        next_cursor,
    })
}

fn history_item_limit(has_person_start: bool) -> usize {
    if has_person_start {
        HISTORY_PAGE_MAX_ITEMS_B198
    } else {
        HISTORY_PAGE_MAX_ITEMS_WITHOUT_PERSON_MESSAGE_B202
    }
}

pub(crate) fn serialized_size(item: &ActivityItemRecord) -> Result<usize, ThreadPartsError> {
    let value = activity_item_json(item)?;
    serde_json::to_vec(&value)
        .map(|bytes| bytes.len())
        .map_err(|_| ThreadPartsError::Encode)
}

/// Read the newest projection of one active or retired thread. None when unknown or deleted.
pub async fn thread_projection(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<Option<ThreadProjection>, ThreadPartsError> {
    let snapshot = store
        .read_model_thread_snapshot(THREAD_RECORD_KIND, thread_id, thread_id, &PART_QUERIES)
        .await
        .map_err(ThreadPartsError::Store)?;
    let Some(row) = snapshot.row else {
        return Ok(None);
    };
    let thread = read_thread_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?;
    if thread.deleted_at.is_some() {
        return Ok(None);
    }
    let position = u64::try_from(snapshot.position).map_err(|_| ThreadPartsError::Decode)?;
    let mut projection = ThreadProjection {
        thread,
        runs: Vec::new(),
        attempts: Vec::new(),
        pending_requests: Vec::new(),
        items: Vec::new(),
        has_older_items: false,
        older_page_token: None,
        position,
        capability_report: None,
    };
    let span = fill_projection_parts(&mut projection, snapshot.parts)?;
    if projection.capability_report.is_none() {
        projection.capability_report = Some(CapabilityReport::acp_base());
    }
    finalize_first_page(store, thread_id, projection, span)
        .await
        .map(Some)
}

struct ActivityReadSpan {
    raw_count: usize,
    oldest_place: Option<i64>,
}

async fn finalize_first_page(
    store: &StoreHandle,
    thread_id: &str,
    mut projection: ThreadProjection,
    span: ActivityReadSpan,
) -> Result<ThreadProjection, ThreadPartsError> {
    projection.items.sort_by_key(|item| item.ordinal);
    let kept = select_first_page_items(&projection.items, &projection.runs)?;
    let older_count = projection.items.len().saturating_sub(kept.len());
    let mut older_links = older_links_from_slice(&projection.items, older_count);
    let raw_limit =
        usize::try_from(FIRST_PAGE_ROW_READ_LIMIT).map_err(|_| ThreadPartsError::Decode)?;
    let needs_more_links =
        !kept.is_empty() && span.raw_count >= raw_limit && older_links.len() < PAIR_LOOKAHEAD_ITEMS;
    if let Some(oldest_place) = span.oldest_place.filter(|_| needs_more_links) {
        let extra = load_older_pair_links(
            store,
            thread_id,
            &projection.runs,
            &projection.items,
            oldest_place,
            PAIR_LOOKAHEAD_ITEMS.saturating_sub(older_links.len()),
        )
        .await?;
        older_links.extend(extra);
    }
    let has_older_items = !older_links.is_empty();
    let final_items = trim_cut_pairs(kept, &older_links);
    projection.has_older_items = has_older_items;
    projection.older_page_token = older_page_token(&final_items, has_older_items);
    projection.items = final_items;
    Ok(projection)
}

struct LookaheadVisibility<'a> {
    runs_by_id: HashMap<&'a str, &'a RunRecord>,
    loaded_notice_runs: HashSet<&'a str>,
    hidden_cache: HashMap<String, bool>,
}

impl<'a> LookaheadVisibility<'a> {
    fn new(runs: &'a [RunRecord], loaded_items: &'a [ActivityItemRecord]) -> Self {
        let runs_by_id = runs.iter().map(|run| (run.run_id.as_str(), run)).collect();
        let loaded_notice_runs = loaded_items
            .iter()
            .filter(|item| item.item_type == ACTIVITY_ITEM_TYPE_NOTICE)
            .filter_map(|item| item.run_id.as_deref())
            .collect();
        Self {
            runs_by_id,
            loaded_notice_runs,
            hidden_cache: HashMap::new(),
        }
    }

    async fn is_item_hidden(
        &mut self,
        store: &StoreHandle,
        item: &ActivityItemRecord,
    ) -> Result<bool, ThreadPartsError> {
        let Some(run_id) = item.run_id.as_deref() else {
            return Ok(false);
        };
        let Some(run) = self.runs_by_id.get(run_id).copied() else {
            return Ok(false);
        };
        if run.status == THREAD_STATUS_QUEUED {
            return Ok(true);
        }
        if run.status != THREAD_STATUS_CANCELLED || run.started_at.is_some() {
            return Ok(false);
        }
        if self.loaded_notice_runs.contains(run_id) {
            return Ok(false);
        }
        if let Some(&hidden) = self.hidden_cache.get(run_id) {
            return Ok(hidden);
        }
        let notice_id = recovery_notice_item_id(run_id);
        let notice = store
            .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &notice_id)
            .await
            .map_err(ThreadPartsError::Store)?;
        let hidden = notice.is_none();
        self.hidden_cache.insert(run_id.to_string(), hidden);
        Ok(hidden)
    }
}

async fn collect_older_links(
    store: &StoreHandle,
    visibility: &mut LookaheadVisibility<'_>,
    rows: Vec<ReadModelRow>,
    extra: &mut Vec<PairLink>,
    max_links: usize,
) -> Result<Option<i64>, ThreadPartsError> {
    let mut last_place = None;
    for row in rows {
        last_place = row.place;
        let item =
            read_activity_item_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?;
        if visibility.is_item_hidden(store, &item).await? {
            continue;
        }
        extra.push(PairLink::from_item(&item));
        if extra.len() >= max_links {
            break;
        }
    }
    Ok(last_place)
}

async fn load_older_pair_links(
    store: &StoreHandle,
    thread_id: &str,
    runs: &[RunRecord],
    loaded_items: &[ActivityItemRecord],
    oldest_place: i64,
    max_links: usize,
) -> Result<Vec<PairLink>, ThreadPartsError> {
    if max_links == 0 {
        return Ok(Vec::new());
    }
    let batch_cap = usize::try_from(THREAD_ROW_READ_BATCH).map_err(|_| ThreadPartsError::Decode)?;
    let mut visibility = LookaheadVisibility::new(runs, loaded_items);
    let mut extra = Vec::with_capacity(max_links);
    let mut below_place = oldest_place;
    while extra.len() < max_links {
        let limit_len = max_links.saturating_sub(extra.len()).min(batch_cap);
        let limit = u32::try_from(limit_len).map_err(|_| ThreadPartsError::Decode)?;
        let snapshot = store
            .read_model_thread_rows_snapshot(
                ACTIVITY_ITEM_RECORD_KIND,
                thread_id,
                Some(below_place),
                limit,
            )
            .await
            .map_err(ThreadPartsError::Store)?;
        let row_count = snapshot.rows.len();
        let last_place =
            collect_older_links(store, &mut visibility, snapshot.rows, &mut extra, max_links)
                .await?;
        if row_count < limit_len || extra.len() >= max_links {
            break;
        }
        below_place = last_place.ok_or(ThreadPartsError::Decode)?;
    }
    Ok(extra)
}

fn fill_projection_parts(
    projection: &mut ThreadProjection,
    parts: Vec<ReadModelRow>,
) -> Result<ActivityReadSpan, ThreadPartsError> {
    let mut span = ActivityReadSpan {
        raw_count: 0,
        oldest_place: None,
    };
    for row in parts {
        if row.kind == ACTIVITY_ITEM_RECORD_KIND {
            span.raw_count = span.raw_count.saturating_add(1);
            if let Some(place) = row.place {
                let oldest = span
                    .oldest_place
                    .map_or(place, |current| current.min(place));
                span.oldest_place = Some(oldest);
            }
        }
        apply_projection_row(projection, row)?;
    }
    sort_projection_parts(projection);
    let items = std::mem::take(&mut projection.items);
    projection.items = visible_items(items, &projection.runs);
    Ok(span)
}

fn apply_projection_row(
    projection: &mut ThreadProjection,
    row: ReadModelRow,
) -> Result<(), ThreadPartsError> {
    match row.kind.as_str() {
        RUN_RECORD_KIND => {
            projection
                .runs
                .push(read_run_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?);
        }
        ATTEMPT_RECORD_KIND => {
            projection
                .attempts
                .push(read_attempt_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?);
        }
        ACTIVITY_ITEM_RECORD_KIND => {
            projection.items.push(
                read_activity_item_record(&row.record_text)
                    .map_err(|_| ThreadPartsError::Decode)?,
            );
        }
        APPROVAL_REQUEST_RECORD_KIND => {
            let record = read_approval_request_record(&row.record_text)
                .map_err(|_| ThreadPartsError::Decode)?;
            if record.state == APPROVAL_REQUEST_STATE_PENDING {
                projection.pending_requests.push(record);
            }
        }
        PENDING_REQUEST_MARK_RECORD_KIND => {}
        THREAD_CAPABILITIES_RECORD_KIND => {
            let record = read_thread_capabilities_record(&row.record_text)
                .map_err(|_| ThreadPartsError::Decode)?;
            projection.capability_report = Some(record.capability_report);
        }
        _ => return Err(ThreadPartsError::Decode),
    }
    Ok(())
}

fn sort_projection_parts(projection: &mut ThreadProjection) {
    projection.runs.sort_by_key(|run| run.ordinal);
    projection.attempts.sort_by_key(|attempt| attempt.ordinal);
    projection.items.sort_by_key(|item| item.ordinal);
    projection.pending_requests.sort_by(|left, right| {
        left.created_at
            .cmp(&right.created_at)
            .then_with(|| left.request_id.cmp(&right.request_id))
    });
}

fn visible_items(items: Vec<ActivityItemRecord>, runs: &[RunRecord]) -> Vec<ActivityItemRecord> {
    let notice_runs: HashSet<&str> = items
        .iter()
        .filter(|item| item.item_type == ACTIVITY_ITEM_TYPE_NOTICE)
        .filter_map(|item| item.run_id.as_deref())
        .collect();
    let hidden: HashSet<&str> = runs
        .iter()
        .filter(|run| run_items_hidden(run, &notice_runs))
        .map(|run| run.run_id.as_str())
        .collect();
    drop(notice_runs);
    items
        .into_iter()
        .filter(|item| {
            item.run_id
                .as_deref()
                .is_none_or(|run_id| !hidden.contains(run_id))
        })
        .collect()
}

fn run_items_hidden(run: &RunRecord, notice_runs: &HashSet<&str>) -> bool {
    if run.status == THREAD_STATUS_QUEUED {
        return true;
    }
    run.status == THREAD_STATUS_CANCELLED
        && run.started_at.is_none()
        && !notice_runs.contains(run.run_id.as_str())
}

/// Check whether non-notice activity items of one run are hidden from the timeline.
pub(crate) async fn run_items_hidden_for_run(
    store: &StoreHandle,
    run_id: &str,
) -> Result<bool, ThreadPartsError> {
    let Some(row_text) = store
        .read_model_row(RUN_RECORD_KIND, run_id)
        .await
        .map_err(ThreadPartsError::Store)?
    else {
        return Ok(false);
    };
    let run = read_run_record(&row_text).map_err(|_| ThreadPartsError::Decode)?;
    if run.status == THREAD_STATUS_QUEUED {
        return Ok(true);
    }
    if run.status == THREAD_STATUS_CANCELLED && run.started_at.is_none() {
        let notice_id = recovery_notice_item_id(run_id);
        let notice = store
            .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &notice_id)
            .await
            .map_err(ThreadPartsError::Store)?;
        return Ok(notice.is_none());
    }
    Ok(false)
}

/// Read one older page of thread history items. Spec 02 B36.
pub async fn thread_history_page(
    store: &StoreHandle,
    thread_id: &str,
    before: Option<&PageToken>,
) -> Result<HistoryPage, ThreadPartsError> {
    let snapshot = store
        .read_model_row_snapshot(THREAD_RECORD_KIND, thread_id)
        .await
        .map_err(ThreadPartsError::Store)?;
    let Some(row) = snapshot.row else {
        return Err(ThreadPartsError::UnknownThread);
    };
    let thread = read_thread_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?;
    if thread.deleted_at.is_some() {
        return Err(ThreadPartsError::UnknownThread);
    }
    let before = before.ok_or(ThreadPartsError::InvalidPageToken)?;
    let cursor = before.ordinal()?;
    crate::history_page::read_history_page(store, thread_id, cursor).await
}
