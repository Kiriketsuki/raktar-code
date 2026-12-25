//! Pure bridge from raktar-client catalog and thread views to app stream data.
//! Spec 14 B11 to B24 and spec 08 B15 to B20.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use raktar_client::{
    CatalogAction, CatalogEvent, CatalogStreamEvent, CatalogView, ClientError, ClientErrorKind,
    ThreadAction, ThreadEvent, ThreadPhase, ThreadStreamEvent, ThreadView,
    default_event_classifier,
};
use raktar_wire::{ErrorPayload, ErrorTag};
use serde_json::Value;

use crate::catalog_adapter::{ID_FIELD, TITLE_FIELD, project_row, removed_thread_ids, thread_row};
use crate::route_view::{CatalogData, ItemOverride, ThreadData, ThreadFailure};
use crate::stream_thread_cache::{
    item_from_projection, next_item_overrides, next_projection, same_override,
};
use crate::thread_data::{HAS_OLDER_ITEMS_FIELD, OLDER_PAGE_TOKEN_FIELD};
use crate::thread_view_keep::ClosedThreadViews;

// The local server binary keeps its version and migration head for one app run.
// raktar-client does not expose the environment profile here, so one stamp is enough.
const CATALOG_SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const CATALOG_MIGRATION_HEAD: Option<i64> = None;
const PROJECTION_THREAD_FIELD: &str = "thread";
const DETAILS_REASON_FIELD: &str = "reason";
const UNKNOWN_THREAD_REASON: &str = "unknown-thread";
const EVENT_TYPE_FIELD: &str = "type";
const UNKNOWN_EVENT_TYPE: &str = "unknown";
const UNKNOWN_THREAD_EVENT_LOG_EVENT: &str = "unknown_thread_event";

pub const STREAM_RETRY_FIRST: Duration = Duration::from_millis(250);
pub const STREAM_RETRY_MAX: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq)]
pub enum StreamAction {
    SubscribeCatalog(Option<u64>),
    ReloadCatalog,
    CloseCatalog,
    SubscribeThread {
        thread_id: String,
        cursor: Option<u64>,
        stream_text: bool,
    },
    UnsubscribeThread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RetryState {
    retry_at: Option<Instant>,
    delay: Duration,
}

impl RetryState {
    fn new() -> Self {
        Self {
            retry_at: None,
            delay: STREAM_RETRY_FIRST,
        }
    }

    fn schedule(&mut self, now: Instant) {
        self.retry_at = now.checked_add(self.delay);
        self.delay = self.delay.saturating_mul(2).min(STREAM_RETRY_MAX);
    }

    fn reset_item(&mut self) {
        self.clear();
    }

    fn clear(&mut self) {
        self.retry_at = None;
        self.delay = STREAM_RETRY_FIRST;
    }

    fn due(&self, now: Instant) -> bool {
        self.retry_at.is_some_and(|at| now >= at)
    }

    fn take_due(&mut self, now: Instant) -> bool {
        if self.due(now) {
            self.retry_at = None;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone)]
struct ThreadStream {
    thread_id: String,
    view: ThreadView,
    failure: Option<ThreadFailure>,
    absent: bool,
    subscription_open: bool,
    retry: RetryState,
    title: Option<String>,
}

#[derive(Default)]
struct ThreadChange {
    content_changed: bool,
    text_item: Option<Arc<ItemOverride>>,
}

impl ThreadChange {
    fn content() -> Self {
        Self {
            content_changed: true,
            text_item: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StreamController {
    catalog: CatalogView,
    catalog_revision: u64,
    catalog_subscription_open: bool,
    catalog_retry: RetryState,
    thread: Option<ThreadStream>,
    thread_revision: u64,
    thread_cache: Option<ThreadData>,
    thread_copies: u64,
    logged_unknown_events: BTreeSet<(String, String)>,
    closed_threads: ClosedThreadViews,
    identity: Option<String>,
    deleted_threads: Vec<String>,
}

impl Default for StreamController {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamController {
    pub fn new() -> Self {
        Self {
            catalog: CatalogView::new(),
            catalog_revision: 0,
            catalog_subscription_open: false,
            catalog_retry: RetryState::new(),
            thread: None,
            thread_revision: 0,
            thread_cache: None,
            thread_copies: 0,
            logged_unknown_events: BTreeSet::new(),
            closed_threads: ClosedThreadViews::new(),
            identity: None,
            deleted_threads: Vec::new(),
        }
    }

    /// Drop closed views of an earlier server identity.
    pub fn set_identity(&mut self, identity: Option<&str>) {
        let next = identity.map(str::to_string);
        if self.identity.is_some() && next.is_some() && self.identity != next {
            self.closed_threads = ClosedThreadViews::new();
            self.deleted_threads.clear();
        }
        self.identity = next;
    }

    pub fn take_deleted_threads(&mut self) -> Vec<String> {
        std::mem::take(&mut self.deleted_threads)
    }

    /// Open the catalog view once for the main window. Spec 14 B11.
    pub fn start(&mut self, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        self.apply_catalog(CatalogEvent::ViewOpened, now, true, &mut actions);
        actions
    }

    /// Open one thread subscription and close the previous one. Spec 08 B15, 14 B17.
    pub fn route_changed(&mut self, thread_id: Option<String>, now: Instant) -> Vec<StreamAction> {
        let same = match (&self.thread, &thread_id) {
            (Some(stream), Some(id)) => stream.thread_id == *id,
            (None, None) => true,
            _ => false,
        };
        if same {
            return Vec::new();
        }
        let mut actions = Vec::new();
        if let Some(stream) = self.thread.take() {
            actions.push(StreamAction::UnsubscribeThread);
            self.closed_threads
                .close(stream.thread_id, stream.view, now);
        }
        self.closed_threads.tick(now);
        if let Some(thread_id) = thread_id {
            let view = self.closed_threads.take(&thread_id).unwrap_or_default();
            let mut stream = ThreadStream {
                thread_id,
                view,
                failure: None,
                absent: false,
                subscription_open: false,
                retry: RetryState::new(),
                title: None,
            };
            apply_thread_view(&mut stream, ThreadEvent::ViewOpened, now, &mut actions);
            self.thread = Some(stream);
        }
        self.refresh_thread_cache(true, None);
        actions
    }

    pub fn catalog_event(&mut self, event: CatalogStreamEvent, now: Instant) -> Vec<StreamAction> {
        self.deleted_threads.extend(removed_thread_ids(&event));
        let (event, closes, item) = map_catalog_stream_event(event);
        if closes {
            self.catalog_subscription_open = false;
            self.catalog_retry.schedule(now);
        }
        if item {
            self.catalog_retry.reset_item();
        }
        let mut actions = Vec::new();
        self.apply_catalog(event, now, true, &mut actions);
        self.resubscribe_absent_thread(now, &mut actions);
        self.refresh_thread_cache(false, None);
        actions
    }

    pub fn thread_event(&mut self, event: ThreadStreamEvent, now: Instant) -> Vec<StreamAction> {
        let unknown = match (&self.thread, &event) {
            (Some(stream), ThreadStreamEvent::Update(update)) => unknown_thread_event_type(update)
                .map(|kind| (stream.thread_id.clone(), kind.to_string())),
            _ => None,
        };
        if let Some((thread_id, event_type)) = unknown {
            self.log_unknown_thread_event(&thread_id, &event_type);
        }
        let mut actions = Vec::new();
        let change = self.handle_thread_event(event, now, &mut actions);
        self.refresh_thread_cache(change.content_changed, change.text_item);
        actions
    }

    fn log_unknown_thread_event(&mut self, thread_id: &str, event_type: &str) {
        let key = (thread_id.to_string(), event_type.to_string());
        if !self.logged_unknown_events.insert(key) {
            return;
        }
        crate::app_log_writer::log_event(
            UNKNOWN_THREAD_EVENT_LOG_EVENT,
            &[("type", event_type), ("thread_id", thread_id)],
        );
    }

    fn handle_thread_event(
        &mut self,
        event: ThreadStreamEvent,
        now: Instant,
        actions: &mut Vec<StreamAction>,
    ) -> ThreadChange {
        let Some(stream) = self.thread.as_mut() else {
            return ThreadChange::default();
        };
        match event {
            ThreadStreamEvent::Snapshot(mut snapshot) => {
                stream.retry.reset_item();
                stream.absent = false;
                stream.failure = None;
                stamp_snapshot_history(&mut snapshot);
                apply_thread_view(stream, ThreadEvent::Snapshot(snapshot), now, actions);
                ThreadChange::content()
            }
            ThreadStreamEvent::Update(update) => apply_thread_update(stream, update, now, actions),
            ThreadStreamEvent::Marker => {
                stream.retry.reset_item();
                stream.absent = false;
                stream.failure = None;
                apply_thread_view(stream, ThreadEvent::Marker, now, actions);
                ThreadChange::default()
            }
            ThreadStreamEvent::Error(payload) => {
                apply_thread_error(stream, &payload, now, actions);
                ThreadChange::default()
            }
            ThreadStreamEvent::Failed(error) => {
                apply_thread_failure_client(stream, &error, now, actions);
                ThreadChange::default()
            }
            ThreadStreamEvent::Closed => {
                stream.subscription_open = false;
                stream.retry.schedule(now);
                apply_thread_view(stream, ThreadEvent::StreamClosed, now, actions);
                ThreadChange::default()
            }
        }
    }

    /// The connection dropped. Keep the content and mark both views held. Spec 14 B8.
    pub fn connection_lost(&mut self, now: Instant) -> Vec<StreamAction> {
        self.catalog_subscription_open = false;
        self.catalog_retry.clear();
        let mut actions = Vec::new();
        self.apply_catalog(CatalogEvent::StreamClosed, now, true, &mut actions);
        if let Some(stream) = self.thread.as_mut() {
            stream.subscription_open = false;
            stream.retry.clear();
            apply_thread_view(stream, ThreadEvent::StreamClosed, now, &mut actions);
        }
        self.refresh_thread_cache(false, None);
        actions
    }

    /// The connection is connected again. Resume streams that closed. Spec 14 B15 and B19.
    pub fn connection_ready(&mut self, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        if !self.catalog_subscription_open {
            self.catalog_retry.clear();
            self.apply_catalog(
                CatalogEvent::Reconnect {
                    server_version: CATALOG_SERVER_VERSION.to_string(),
                    migration_head: CATALOG_MIGRATION_HEAD,
                },
                now,
                true,
                &mut actions,
            );
        }
        let needs_thread = self.thread.as_ref().is_some_and(|stream| {
            !stream.subscription_open && stream.view.phase() != ThreadPhase::Deleted
        });
        if needs_thread && let Some(stream) = self.thread.as_mut() {
            stream.retry.clear();
            apply_thread_view(stream, ThreadEvent::Reconnect, now, &mut actions);
        }
        self.refresh_thread_cache(false, None);
        actions
    }

    /// Feed the clock into both views and start a due stream retry. Spec 14 E8, E9.
    pub fn tick(&mut self, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        self.apply_catalog(CatalogEvent::Tick, now, false, &mut actions);
        let mut content_changed = false;
        if let Some(stream) = self.thread.as_mut() {
            let before_projection = stream.view.projection().is_some();
            let view = std::mem::take(&mut stream.view);
            let (view, action) = view.apply(ThreadEvent::Tick, now);
            stream.view = view;
            map_thread_action(stream, action, &mut actions);
            content_changed = stream.view.projection().is_some() != before_projection;
        }
        self.retry_catalog(now, &mut actions);
        self.retry_thread(now, &mut actions);
        self.closed_threads.tick(now);
        self.refresh_thread_cache(content_changed, None);
        actions
    }

    fn retry_catalog(&mut self, now: Instant, actions: &mut Vec<StreamAction>) {
        if !self.catalog_retry.take_due(now) || self.catalog_subscription_open {
            return;
        }
        self.apply_catalog(
            CatalogEvent::Reconnect {
                server_version: CATALOG_SERVER_VERSION.to_string(),
                migration_head: CATALOG_MIGRATION_HEAD,
            },
            now,
            true,
            actions,
        );
    }

    fn retry_thread(&mut self, now: Instant, actions: &mut Vec<StreamAction>) {
        let due = self.thread.as_ref().is_some_and(|stream| {
            !stream.subscription_open
                && stream.retry.due(now)
                && stream.view.phase() != ThreadPhase::Deleted
        });
        if due && let Some(stream) = self.thread.as_mut() {
            stream.retry.take_due(now);
            apply_thread_view(stream, ThreadEvent::Reconnect, now, actions);
        }
    }

    fn resubscribe_absent_thread(&mut self, now: Instant, actions: &mut Vec<StreamAction>) {
        let Some(stream) = self.thread.as_ref() else {
            return;
        };
        let thread_id = stream.thread_id.clone();
        let needs = stream.absent
            && !stream.subscription_open
            && stream.view.phase() != ThreadPhase::Deleted;
        if !needs || !self.catalog_lists(&thread_id) {
            return;
        }
        if let Some(stream) = self.thread.as_mut() {
            stream.absent = false;
            apply_thread_view(stream, ThreadEvent::Reconnect, now, actions);
        }
    }

    fn catalog_lists(&self, thread_id: &str) -> bool {
        self.catalog
            .threads()
            .iter()
            .chain(self.catalog.retired_threads().iter())
            .any(|row| row.get(ID_FIELD).and_then(Value::as_str) == Some(thread_id))
    }

    pub fn catalog_revision(&self) -> u64 {
        self.catalog_revision
    }

    pub fn thread_revision(&self) -> u64 {
        self.thread_revision
    }

    #[cfg(test)]
    fn thread_copies(&self) -> u64 {
        self.thread_copies
    }

    pub fn catalog_data(&self) -> CatalogData {
        CatalogData {
            phase: self.catalog.phase(),
            projects: self
                .catalog
                .projects()
                .iter()
                .filter_map(project_row)
                .collect::<Vec<_>>()
                .into(),
            threads: self
                .catalog
                .threads()
                .iter()
                .chain(self.catalog.retired_threads().iter())
                .filter_map(thread_row)
                .collect::<Vec<_>>()
                .into(),
        }
    }

    pub fn thread_data(&self) -> Option<ThreadData> {
        self.thread_cache.clone()
    }

    fn refresh_thread_cache(
        &mut self,
        content_changed: bool,
        text_item: Option<Arc<ItemOverride>>,
    ) {
        let StreamController {
            thread,
            thread_cache,
            thread_revision,
            thread_copies,
            ..
        } = self;
        let Some(stream) = thread.as_ref() else {
            if thread_cache.take().is_some() {
                *thread_revision = thread_revision.wrapping_add(1);
            }
            return;
        };
        let view = &stream.view;
        let has_projection = view.projection().is_some();
        let previous = thread_cache.as_ref();
        let item_overrides = next_item_overrides(previous, content_changed, text_item);
        let override_changed = !same_override(
            previous.and_then(|cached| cached.item_overrides.as_ref()),
            item_overrides.as_ref(),
        );
        if !content_changed
            && !override_changed
            && !thread_cache_changed(previous, stream, view, has_projection)
        {
            return;
        }
        *thread_revision = thread_revision.wrapping_add(1);
        let projection =
            next_projection(previous, view.projection(), content_changed, thread_copies);
        *thread_cache = Some(ThreadData {
            thread_id: stream.thread_id.clone(),
            revision: *thread_revision,
            phase: view.phase(),
            has_projection,
            failure: stream.failure.clone(),
            absent: stream.absent,
            title: stream.title.clone(),
            note: view.note(),
            projection,
            item_overrides,
        });
    }

    fn apply_catalog(
        &mut self,
        event: CatalogEvent,
        now: Instant,
        bump: bool,
        actions: &mut Vec<StreamAction>,
    ) {
        let catalog = std::mem::take(&mut self.catalog);
        let (catalog, action) = catalog.apply(event, now);
        self.catalog = catalog;
        if bump || action != CatalogAction::None {
            self.catalog_revision = self.catalog_revision.wrapping_add(1);
        }
        map_catalog_action(&mut self.catalog_subscription_open, action, actions);
    }
}

fn map_catalog_action(open: &mut bool, action: CatalogAction, actions: &mut Vec<StreamAction>) {
    match action {
        CatalogAction::None => {}
        CatalogAction::Open(cursor) => {
            *open = true;
            actions.push(StreamAction::SubscribeCatalog(cursor));
        }
        CatalogAction::Reload => {
            *open = true;
            actions.push(StreamAction::ReloadCatalog);
        }
        CatalogAction::Close => {
            *open = false;
            actions.push(StreamAction::CloseCatalog);
        }
    }
}

fn map_catalog_stream_event(event: CatalogStreamEvent) -> (CatalogEvent, bool, bool) {
    match event {
        CatalogStreamEvent::Snapshot(snapshot) => (
            CatalogEvent::Snapshot {
                snapshot,
                server_version: CATALOG_SERVER_VERSION.to_string(),
                migration_head: CATALOG_MIGRATION_HEAD,
            },
            false,
            true,
        ),
        CatalogStreamEvent::Update(update) => (CatalogEvent::Update(update), false, true),
        CatalogStreamEvent::Marker(cursor) => (CatalogEvent::Marker(cursor), false, true),
        // A stream error keeps the rows and starts the retry wait of E8.
        CatalogStreamEvent::Error(_) | CatalogStreamEvent::Failed(_) => {
            (CatalogEvent::StreamClosed, true, false)
        }
        CatalogStreamEvent::Closed => (CatalogEvent::StreamClosed, true, false),
    }
}

fn apply_thread_view(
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

fn apply_thread_update(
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

fn unknown_thread_event_type(update: &raktar_wire::ThreadUpdate) -> Option<&str> {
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

fn apply_thread_error(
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

fn apply_thread_failure_client(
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

fn thread_cache_changed(
    previous: Option<&ThreadData>,
    stream: &ThreadStream,
    view: &ThreadView,
    has_projection: bool,
) -> bool {
    match previous {
        Some(cached) => {
            cached.thread_id != stream.thread_id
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

fn map_thread_action(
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

fn is_unknown_thread_payload(payload: &ErrorPayload) -> bool {
    payload.tag == ErrorTag::NotFound
        && payload
            .details
            .as_ref()
            .and_then(|details| details.get(DETAILS_REASON_FIELD))
            .and_then(Value::as_str)
            == Some(UNKNOWN_THREAD_REASON)
}

fn is_authorization_payload(payload: &ErrorPayload) -> bool {
    matches!(
        payload.tag,
        ErrorTag::ScopeDenied | ErrorTag::Unauthenticated
    )
}

fn is_unknown_thread_client(error: &ClientError) -> bool {
    match error.kind() {
        ClientErrorKind::Server(payload) => is_unknown_thread_payload(payload.as_ref()),
        ClientErrorKind::Transport
        | ClientErrorKind::Protocol
        | ClientErrorKind::Input
        | ClientErrorKind::Runtime => false,
    }
}

fn is_authorization_client(error: &ClientError) -> bool {
    match error.kind() {
        ClientErrorKind::Server(payload) => is_authorization_payload(payload.as_ref()),
        ClientErrorKind::Transport
        | ClientErrorKind::Protocol
        | ClientErrorKind::Input
        | ClientErrorKind::Runtime => false,
    }
}

fn failure_from_payload(payload: &ErrorPayload) -> ThreadFailure {
    let cause = if payload.message.trim().is_empty() {
        payload.tag.as_str().to_string()
    } else {
        payload.message.clone()
    };
    ThreadFailure { cause }
}

fn failure_from_client(error: &ClientError) -> ThreadFailure {
    let cause = if error.message().trim().is_empty() {
        error.tag().to_string()
    } else {
        error.message().to_string()
    };
    ThreadFailure { cause }
}

fn stamp_snapshot_history(snapshot: &mut raktar_wire::ThreadSnapshot) {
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

fn thread_title(projection: Option<&Value>) -> Option<String> {
    projection
        .and_then(|value| value.get(PROJECTION_THREAD_FIELD))
        .and_then(|thread| thread.get(TITLE_FIELD))
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty())
        .map(str::to_string)
}

#[cfg(test)]
#[path = "stream_controller_tests.rs"]
mod tests;
