//! Pure bridge from raktar-client catalog and thread views to app stream data.
//! Spec 14 B11 to B24 and spec 08 B15 to B20.

use std::time::{Duration, Instant};

use raktar_client::{
    CatalogAction, CatalogEvent, CatalogStreamEvent, CatalogView, ClientError, ClientErrorKind,
    ThreadAction, ThreadEvent, ThreadPhase, ThreadStreamEvent, ThreadView,
};
use raktar_wire::{CATALOG_ROW_ID_FIELD, ErrorPayload, ErrorTag};
use serde_json::Value;

use crate::catalog_data::{CREATED_AT_FIELD, LAST_PERSON_MESSAGE_AT_FIELD, UPDATED_AT_FIELD};
use crate::route_view::{CatalogData, ProjectRow, ThreadData, ThreadFailure, ThreadRow};

// The local server binary keeps its version and migration head for one app run.
// raktar-client does not expose the environment profile here, so one stamp is enough.
const CATALOG_SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const CATALOG_MIGRATION_HEAD: Option<i64> = None;
const ID_FIELD: &str = CATALOG_ROW_ID_FIELD;
const TITLE_FIELD: &str = "title";
const PROJECT_ID_FIELD: &str = "project_id";
const PROJECTION_THREAD_FIELD: &str = "thread";
const DETAILS_REASON_FIELD: &str = "reason";
const UNKNOWN_THREAD_REASON: &str = "unknown-thread";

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

#[derive(Debug, Clone)]
pub struct StreamController {
    catalog: CatalogView,
    catalog_revision: u64,
    catalog_subscription_open: bool,
    catalog_retry: RetryState,
    thread: Option<ThreadStream>,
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
        }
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
        if self.thread.take().is_some() {
            actions.push(StreamAction::UnsubscribeThread);
        }
        if let Some(thread_id) = thread_id {
            let mut stream = ThreadStream {
                thread_id,
                view: ThreadView::new(),
                failure: None,
                absent: false,
                subscription_open: false,
                retry: RetryState::new(),
                title: None,
            };
            apply_thread_view(&mut stream, ThreadEvent::ViewOpened, now, &mut actions);
            self.thread = Some(stream);
        }
        actions
    }

    pub fn catalog_event(&mut self, event: CatalogStreamEvent, now: Instant) -> Vec<StreamAction> {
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
        actions
    }

    pub fn thread_event(&mut self, event: ThreadStreamEvent, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        let Some(stream) = self.thread.as_mut() else {
            return actions;
        };
        match event {
            ThreadStreamEvent::Snapshot(snapshot) => {
                stream.retry.reset_item();
                stream.absent = false;
                stream.failure = None;
                apply_thread_view(stream, ThreadEvent::Snapshot(snapshot), now, &mut actions);
            }
            ThreadStreamEvent::Update(update) => {
                stream.retry.reset_item();
                apply_thread_view(stream, ThreadEvent::Update(update), now, &mut actions);
            }
            ThreadStreamEvent::Marker => {
                stream.retry.reset_item();
                stream.absent = false;
                stream.failure = None;
                apply_thread_view(stream, ThreadEvent::Marker, now, &mut actions);
            }
            ThreadStreamEvent::Error(payload) => {
                let absent = is_unknown_thread_payload(&payload);
                let failure = if absent {
                    None
                } else {
                    Some(failure_from_payload(&payload))
                };
                let retry = !absent && !is_authorization_payload(&payload);
                apply_thread_failure(stream, absent, failure, retry, now, &mut actions);
            }
            ThreadStreamEvent::Failed(error) => {
                let absent = is_unknown_thread_client(&error);
                let failure = if absent {
                    None
                } else {
                    Some(failure_from_client(&error))
                };
                let retry = !absent && !is_authorization_client(&error);
                apply_thread_failure(stream, absent, failure, retry, now, &mut actions);
            }
            ThreadStreamEvent::Closed => {
                stream.subscription_open = false;
                stream.retry.schedule(now);
                apply_thread_view(stream, ThreadEvent::StreamClosed, now, &mut actions);
            }
        }
        actions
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
        actions
    }

    /// Feed the clock into both views and start a due stream retry. Spec 14 E8, E9.
    pub fn tick(&mut self, now: Instant) -> Vec<StreamAction> {
        let mut actions = Vec::new();
        self.apply_catalog(CatalogEvent::Tick, now, false, &mut actions);
        if let Some(stream) = self.thread.as_mut() {
            let view = std::mem::take(&mut stream.view);
            let (view, action) = view.apply(ThreadEvent::Tick, now);
            stream.view = view;
            map_thread_action(stream, action, &mut actions);
        }
        self.retry_catalog(now, &mut actions);
        self.retry_thread(now, &mut actions);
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
        self.thread.as_ref().map(|stream| ThreadData {
            thread_id: stream.thread_id.clone(),
            phase: stream.view.phase(),
            has_projection: stream.view.projection().is_some(),
            failure: stream.failure.clone(),
            absent: stream.absent,
            title: stream.title.clone(),
        })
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

fn project_row(value: &Value) -> Option<ProjectRow> {
    let project_id = value.get(ID_FIELD)?.as_str()?.to_string();
    Some(ProjectRow {
        project_id,
        title: text_field(value, TITLE_FIELD),
        updated_at: text_field(value, UPDATED_AT_FIELD),
    })
}

fn thread_row(value: &Value) -> Option<ThreadRow> {
    let thread_id = value.get(ID_FIELD)?.as_str()?.to_string();
    Some(ThreadRow {
        thread_id,
        project_id: text_field(value, PROJECT_ID_FIELD),
        title: text_field(value, TITLE_FIELD),
        created_at: text_field(value, CREATED_AT_FIELD),
        last_person_message_at: value
            .get(LAST_PERSON_MESSAGE_AT_FIELD)
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn text_field(value: &Value, name: &str) -> String {
    value
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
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
mod tests {
    use super::*;
    use raktar_client::CatalogPhase;
    use raktar_wire::{
        CATALOG_CHANGE_THREAD_REMOVED, CatalogChange, CatalogLocation, CatalogSnapshot,
        CatalogUpdate, ErrorTag, ThreadSnapshot,
    };
    use serde_json::json;

    fn apply_actions(
        open_catalog: &mut bool,
        open_thread: &mut Option<String>,
        actions: &[StreamAction],
    ) {
        for action in actions {
            match action {
                StreamAction::SubscribeCatalog(_) | StreamAction::ReloadCatalog => {
                    assert!(!*open_catalog, "catalog subscription opened twice");
                    *open_catalog = true;
                }
                StreamAction::CloseCatalog => {
                    assert!(*open_catalog, "catalog subscription closed twice");
                    *open_catalog = false;
                }
                StreamAction::SubscribeThread { thread_id, .. } => {
                    assert!(open_thread.is_none(), "thread subscription opened twice");
                    *open_thread = Some(thread_id.clone());
                }
                StreamAction::UnsubscribeThread => {
                    assert!(open_thread.take().is_some(), "thread closed twice");
                }
            }
        }
    }

    fn snapshot() -> CatalogSnapshot {
        CatalogSnapshot {
            cursor: 1,
            projects: vec![json!({"id": "p1", "title": "Work"})],
            threads: vec![json!({"id": "t1", "project_id": "p1", "title": "Alpha"})],
            retired_threads: Vec::new(),
        }
    }

    #[test]
    fn b11_b17_r1_7_one_catalog_and_one_thread_subscription_with_no_leak() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        let mut catalog_open = false;
        let mut thread_open: Option<String> = None;
        let start = controller.start(now);
        apply_actions(&mut catalog_open, &mut thread_open, &start);
        assert!(catalog_open);
        assert!(thread_open.is_none());
        let first = controller.route_changed(Some("t1".to_string()), now);
        apply_actions(&mut catalog_open, &mut thread_open, &first);
        assert_eq!(thread_open.as_deref(), Some("t1"));
        for index in 0..20 {
            let route = format!("thread-{index}");
            let actions = controller.route_changed(Some(route.clone()), now);
            assert!(
                actions
                    .iter()
                    .any(|action| matches!(action, StreamAction::UnsubscribeThread))
            );
            apply_actions(&mut catalog_open, &mut thread_open, &actions);
            assert_eq!(thread_open.as_deref(), Some(route.as_str()));
            assert!(catalog_open);
        }
        let close = controller.route_changed(None, now);
        apply_actions(&mut catalog_open, &mut thread_open, &close);
        assert!(thread_open.is_none());
        assert!(catalog_open);
        let again = controller.route_changed(None, now);
        assert!(again.is_empty());
    }

    fn open_live_thread(controller: &mut StreamController, now: Instant) {
        let _ = controller.start(now);
        let _ = controller.route_changed(Some("t1".to_string()), now);
        let _ = controller.catalog_event(CatalogStreamEvent::Snapshot(snapshot()), now);
        let _ = controller.catalog_event(CatalogStreamEvent::Marker(None), now);
        let thread_snapshot = ThreadSnapshot {
            cursor: 4,
            projection: json!({"thread": {"thread_id": "t1", "title": "Alpha"}}),
            older_page_token: None,
            has_older_items: None,
        };
        let _ = controller.thread_event(ThreadStreamEvent::Snapshot(thread_snapshot), now);
        let _ = controller.thread_event(ThreadStreamEvent::Marker, now);
    }

    #[test]
    fn b17_r1_3_controller_keeps_data_over_a_reconnect() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        open_live_thread(&mut controller, now);
        assert_eq!(controller.catalog_data().phase, CatalogPhase::Live);
        assert_eq!(
            controller.thread_data().and_then(|data| data.title),
            Some("Alpha".to_string())
        );
        let lost = controller.connection_lost(now);
        assert!(lost.is_empty());
        assert_eq!(controller.catalog_data().phase, CatalogPhase::Held);
        let held = controller.thread_data().expect("held thread data");
        assert_eq!(held.phase, ThreadPhase::Held);
        assert!(held.has_projection);
        assert_eq!(controller.catalog_data().threads.len(), 1);
        let ready = controller.connection_ready(now);
        assert!(
            ready
                .iter()
                .any(|action| matches!(action, StreamAction::SubscribeCatalog(Some(1))))
        );
        assert!(ready.iter().any(|action| matches!(
            action,
            StreamAction::SubscribeThread {
                cursor: Some(4),
                ..
            }
        )));
    }

    #[test]
    fn b18_e5_e6_r1_3_controller_reports_thread_failure_and_catalog_removal() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        open_live_thread(&mut controller, now);
        let _ = controller.thread_event(
            ThreadStreamEvent::Error(ErrorPayload::new(ErrorTag::InternalError, "boom")),
            now,
        );
        let failed = controller.thread_data().expect("failed thread data");
        assert_eq!(
            failed.failure.map(|failure| failure.cause),
            Some("boom".to_string())
        );
        let removed = CatalogUpdate {
            cursor: 2,
            change: Some(CatalogChange {
                change_type: CATALOG_CHANGE_THREAD_REMOVED.to_string(),
                location: Some(CatalogLocation::Active),
                record: None,
                id: Some("t1".to_string()),
            }),
        };
        let _ = controller.catalog_event(CatalogStreamEvent::Update(removed), now);
        assert!(controller.catalog_data().thread("t1").is_none());
    }

    #[test]
    fn b16_catalog_rows_and_projection_title_are_plain_data() {
        let value = json!({
            "id": "t9",
            "project_id": "p9",
            "title": "Nine",
            "created_at": "2027-01-01T00:00:00Z",
            "last_person_message_at": "2027-01-01T00:05:00Z",
        });
        let row = thread_row(&value).expect("thread row");
        assert_eq!(row.thread_id, "t9");
        assert_eq!(row.project_id, "p9");
        assert_eq!(row.title, "Nine");
        assert_eq!(row.created_at, "2027-01-01T00:00:00Z");
        assert_eq!(
            row.last_person_message_at.as_deref(),
            Some("2027-01-01T00:05:00Z")
        );
        let without_time =
            thread_row(&json!({"id": "t8", "project_id": "p9"})).expect("thread row without time");
        assert_eq!(without_time.last_person_message_at, None);
        assert_eq!(without_time.created_at, "");
        let project = project_row(&json!({"id": "p9", "title": "Nine", "updated_at": "t"}))
            .expect("project row");
        assert_eq!(project.updated_at, "t");
        assert!(thread_row(&json!({"title": "No id"})).is_none());
        let title = thread_title(Some(&json!({"thread": {"title": "Renamed"}})));
        assert_eq!(title.as_deref(), Some("Renamed"));
    }

    #[test]
    fn e8_b150_r1_3_catalog_stream_error_keeps_rows_and_retries() {
        let now = Instant::now();
        let mut controller = StreamController::new();
        let _ = controller.start(now);
        let actions = controller.catalog_event(
            CatalogStreamEvent::Failed(ClientError::protocol("bad")),
            now,
        );
        assert!(actions.is_empty());
        assert_eq!(controller.catalog_data().phase, CatalogPhase::Empty);
        let retry = controller.tick(now + STREAM_RETRY_FIRST);
        assert!(
            retry
                .iter()
                .any(|action| matches!(action, StreamAction::SubscribeCatalog(None)))
        );
    }
}
