//! Batched reader for one older thread history page. Issue #402.

use std::collections::HashSet;

use raktar_core::{
    ACTIVITY_ITEM_RECORD_KIND, ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, APPROVAL_REQUEST_RECORD_KIND,
    RUN_RECORD_KIND, THREAD_STATUS_CANCELLED, THREAD_STATUS_QUEUED, read_run_record,
    recovery_notice_item_id,
};
use raktar_messages::{ActivityItemRecord, from_text};
use raktar_store::ReadModelRow;

use crate::store_task::StoreHandle;
use crate::thread_parts::pair_cut::{
    CutRunLookup, MAX_PAIR_LOOKUP_READS_U32, log_pair_lookup_failure, resolve_cut_run_links,
    run_ordinal_base, trim_cut_pairs,
};
use crate::thread_parts::{
    HISTORY_PAGE_MAX_BYTES_B200, HISTORY_PAGE_MAX_ITEMS_B198,
    HISTORY_PAGE_MAX_ITEMS_WITHOUT_PERSON_MESSAGE_B202, HISTORY_PAGE_MAX_PERSON_RUNS_B198,
    HISTORY_PAGE_MAX_RUNS_B198, HistoryPage, PageToken, THREAD_ROW_READ_BATCH, ThreadPartsError,
    is_person_message, serialized_size,
};

struct KeptItem {
    item: ActivityItemRecord,
    size: usize,
}

struct PageBuilder {
    kept: Vec<KeptItem>,
    first_after_kept_run: Option<String>,
    bytes: usize,
    collecting: bool,
    person_start_found: bool,
    thread_ended: bool,
    read_count: usize,
    current_run: Option<String>,
    run_oldest_person: bool,
    run_oldest_index: usize,
    runs_on_page: usize,
    person_runs_on_page: usize,
    runs_with_approval: HashSet<String>,
}

impl PageBuilder {
    fn new() -> Self {
        Self {
            kept: Vec::new(),
            first_after_kept_run: None,
            bytes: 0,
            collecting: true,
            person_start_found: false,
            thread_ended: false,
            read_count: 0,
            current_run: None,
            run_oldest_person: false,
            run_oldest_index: 0,
            runs_on_page: 0,
            person_runs_on_page: 0,
            runs_with_approval: HashSet::new(),
        }
    }

    fn push(&mut self, item: ActivityItemRecord) -> Result<(), ThreadPartsError> {
        let index = self.read_count;
        if item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST
            && let Some(run_id) = item.run_id.as_deref()
        {
            self.runs_with_approval.insert(run_id.to_string());
        }
        self.track_run(index, &item);
        if self.collecting {
            self.collect(item)?;
        }
        self.read_count += 1;
        Ok(())
    }

    fn track_run(&mut self, index: usize, item: &ActivityItemRecord) {
        let Some(run_id) = item.run_id.as_deref() else {
            return;
        };
        if self.current_run.as_deref() == Some(run_id) {
            self.run_oldest_person = is_person_message(item);
            self.run_oldest_index = index;
            return;
        }
        if self.current_run.is_some() {
            self.close_run();
        }
        self.current_run = Some(run_id.to_string());
        self.run_oldest_person = is_person_message(item);
        self.run_oldest_index = index;
    }

    fn close_run(&mut self) {
        if self.current_run.take().is_none() {
            return;
        }
        let start_index = self.run_oldest_index;
        let person = self.run_oldest_person;
        if person {
            self.person_start_found = true;
        }
        if start_index >= self.kept.len() {
            return;
        }
        self.runs_on_page += 1;
        if person {
            self.person_runs_on_page += 1;
        }
        let run_bound = self.runs_on_page >= HISTORY_PAGE_MAX_RUNS_B198
            || self.person_runs_on_page >= HISTORY_PAGE_MAX_PERSON_RUNS_B198;
        if run_bound {
            self.truncate_kept(start_index + 1);
            self.collecting = false;
        }
    }

    fn truncate_kept(&mut self, len: usize) {
        if len >= self.kept.len() {
            return;
        }
        self.first_after_kept_run = self.kept.get(len).and_then(|kept| kept.item.run_id.clone());
        self.kept.truncate(len);
        let mut bytes = 0_usize;
        for kept in &self.kept {
            bytes = bytes.saturating_add(kept.size);
        }
        self.bytes = bytes;
    }

    fn collect(&mut self, item: ActivityItemRecord) -> Result<(), ThreadPartsError> {
        let size = serialized_size(&item)?;
        let fits =
            self.kept.is_empty() || self.bytes.saturating_add(size) <= HISTORY_PAGE_MAX_BYTES_B200;
        if !fits || self.kept.len() >= HISTORY_PAGE_MAX_ITEMS_B198 {
            self.collecting = false;
            if self.first_after_kept_run.is_none() {
                self.first_after_kept_run = item.run_id;
            }
            return Ok(());
        }
        self.kept.push(KeptItem { item, size });
        self.bytes = self.bytes.saturating_add(size);
        Ok(())
    }

    fn finish_thread(&mut self) {
        self.close_run();
        self.thread_ended = true;
    }

    fn page_len(&self) -> Option<usize> {
        if self.person_start_found {
            if self.collecting && !self.thread_ended {
                return None;
            }
            return Some(self.kept.len());
        }
        if !self.thread_ended {
            return None;
        }
        Some(self.without_person_len())
    }

    fn without_person_len(&self) -> usize {
        let mut len = 0_usize;
        let mut bytes = 0_usize;
        for kept in &self.kept {
            let fits = len == 0 || bytes.saturating_add(kept.size) <= HISTORY_PAGE_MAX_BYTES_B200;
            if !fits || len >= HISTORY_PAGE_MAX_ITEMS_WITHOUT_PERSON_MESSAGE_B202 {
                break;
            }
            len += 1;
            bytes = bytes.saturating_add(kept.size);
        }
        len
    }

    fn is_complete(&self) -> bool {
        let Some(len) = self.page_len() else {
            return false;
        };
        if self.thread_ended {
            return true;
        }
        if self.current_run.is_some() && self.run_oldest_index < len {
            return false;
        }
        self.read_count > len
    }

    fn cut_run_continues(&self, len: usize, cut_run_id: &str) -> bool {
        if let Some(after) = self.kept.get(len) {
            return after.item.run_id.as_deref() == Some(cut_run_id);
        }
        self.first_after_kept_run.as_deref() == Some(cut_run_id)
    }

    fn saw_run_start(&self, run_id: &str) -> bool {
        self.thread_ended || self.current_run.as_deref() != Some(run_id)
    }

    fn run_has_approval(&self, run_id: &str) -> bool {
        self.runs_with_approval.contains(run_id)
    }

    fn build_page(&self) -> Result<HistoryPage, ThreadPartsError> {
        let Some(len) = self.page_len() else {
            return Err(ThreadPartsError::Decode);
        };
        let has_older_items = len < self.read_count;
        let mut items = Vec::with_capacity(len);
        for kept in self.kept.iter().take(len) {
            items.push(kept.item.clone());
        }
        let next_cursor = if has_older_items {
            items
                .last()
                .map(|item| PageToken::from_ordinal(item.ordinal))
        } else {
            None
        };
        items.reverse();
        Ok(HistoryPage {
            items,
            has_older_items,
            next_cursor,
        })
    }
}

fn decode_item(row: &ReadModelRow) -> Result<ActivityItemRecord, ThreadPartsError> {
    from_text(&row.record_text).map_err(|_| ThreadPartsError::Decode)
}

pub(crate) async fn read_history_page(
    store: &StoreHandle,
    thread_id: &str,
    cursor: u64,
) -> Result<HistoryPage, ThreadPartsError> {
    let hidden = hidden_item_runs(store, thread_id).await?;
    let batch = THREAD_ROW_READ_BATCH;
    let batch_len = usize::try_from(batch).map_err(|_| ThreadPartsError::Decode)?;
    let mut below_place =
        Some(i64::try_from(cursor).map_err(|_| ThreadPartsError::InvalidPageToken)?);
    let mut builder = PageBuilder::new();
    loop {
        let snapshot = store
            .read_model_thread_rows_snapshot(
                ACTIVITY_ITEM_RECORD_KIND,
                thread_id,
                below_place,
                batch,
            )
            .await
            .map_err(ThreadPartsError::Store)?;
        let row_count = snapshot.rows.len();
        let mut last_place = None;
        for row in snapshot.rows {
            last_place = row.place;
            let item = decode_item(&row)?;
            if item
                .run_id
                .as_deref()
                .is_some_and(|run_id| hidden.contains(run_id))
            {
                continue;
            }
            builder.push(item)?;
            if builder.is_complete() {
                return finish_history_page(store, thread_id, &builder).await;
            }
        }
        if row_count < batch_len {
            builder.finish_thread();
            return finish_history_page(store, thread_id, &builder).await;
        }
        let Some(place) = last_place else {
            return Err(ThreadPartsError::Decode);
        };
        below_place = Some(place);
    }
}

async fn finish_history_page(
    store: &StoreHandle,
    thread_id: &str,
    builder: &PageBuilder,
) -> Result<HistoryPage, ThreadPartsError> {
    let mut page = builder.build_page()?;
    if !page.has_older_items {
        return Ok(page);
    }
    let Some(oldest) = page.items.first() else {
        return Ok(page);
    };
    let Some(cut_run_id) = oldest.run_id.as_deref() else {
        return Ok(page);
    };
    if !builder.cut_run_continues(page.items.len(), cut_run_id) {
        return Ok(page);
    }
    if builder.saw_run_start(cut_run_id) && !builder.run_has_approval(cut_run_id) {
        return Ok(page);
    }
    let oldest_ordinal = oldest.ordinal;
    let cut_run_id = cut_run_id.to_string();
    let Some(approval_places) = read_older_approval_places(store, thread_id, oldest_ordinal).await
    else {
        return Ok(page);
    };
    let lookup = CutRunLookup {
        thread_id,
        cut_run_id: &cut_run_id,
        oldest_ordinal,
        page_items: &page.items,
        loaded_older: &[],
        approval_places: &approval_places,
    };
    let Some(older_links) = resolve_cut_run_links(store, &lookup).await else {
        return Ok(page);
    };
    page.items = trim_cut_pairs(page.items, &older_links);
    page.next_cursor = page
        .items
        .first()
        .map(|item| PageToken::from_ordinal(item.ordinal));
    Ok(page)
}

async fn read_older_approval_places(
    store: &StoreHandle,
    thread_id: &str,
    oldest_ordinal: u64,
) -> Option<Vec<(String, i64)>> {
    let oldest_place = i64::try_from(oldest_ordinal).ok()?;
    let run_base = i64::try_from(run_ordinal_base(oldest_ordinal)).ok()?;
    let snapshot = match store
        .read_model_thread_rows_in_range_snapshot(
            APPROVAL_REQUEST_RECORD_KIND,
            thread_id,
            run_base,
            oldest_place,
            MAX_PAIR_LOOKUP_READS_U32,
        )
        .await
    {
        Ok(snapshot) => snapshot,
        Err(error) => {
            log_pair_lookup_failure(thread_id, error.tag());
            return None;
        }
    };
    let mut places = Vec::new();
    for row in snapshot.rows {
        let Some(place) = row.place else {
            continue;
        };
        places.push((row.key, place));
    }
    Some(places)
}

async fn hidden_item_runs(
    store: &StoreHandle,
    thread_id: &str,
) -> Result<HashSet<String>, ThreadPartsError> {
    let mut hidden = HashSet::new();
    let batch = THREAD_ROW_READ_BATCH;
    let batch_len = usize::try_from(batch).map_err(|_| ThreadPartsError::Decode)?;
    let mut below_place: Option<i64> = None;
    loop {
        let snapshot = store
            .read_model_thread_rows_snapshot(RUN_RECORD_KIND, thread_id, below_place, batch)
            .await
            .map_err(ThreadPartsError::Store)?;
        let row_count = snapshot.rows.len();
        let mut last_place = None;
        for row in snapshot.rows {
            last_place = row.place;
            let run = read_run_record(&row.record_text).map_err(|_| ThreadPartsError::Decode)?;
            if run.status == THREAD_STATUS_QUEUED {
                hidden.insert(run.run_id);
            } else if run.status == THREAD_STATUS_CANCELLED && run.started_at.is_none() {
                let notice_id = recovery_notice_item_id(&run.run_id);
                let notice = store
                    .read_model_row(ACTIVITY_ITEM_RECORD_KIND, &notice_id)
                    .await
                    .map_err(ThreadPartsError::Store)?;
                if notice.is_none() {
                    hidden.insert(run.run_id);
                }
            }
        }
        if row_count < batch_len {
            break;
        }
        let Some(place) = last_place else {
            return Err(ThreadPartsError::Decode);
        };
        below_place = Some(place);
    }
    Ok(hidden)
}
