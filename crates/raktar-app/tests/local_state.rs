use raktar_app::client_ids::IdError;
use raktar_app::local_state::{
    Draft, DraftOpenError, DueWrites, LOCAL_STATE_RETRY_DELAY_MS, LOCAL_STATE_RETRY_LIMIT,
    LOCAL_STATE_SLOW_RETRY_DELAY_MS, LocalState, PromotionTarget, SidebarState,
    THREAD_TEXT_WRITE_DELAY_MS, WriteSchedule, complete_draft_promotion, flush_writes,
    link_draft_for_send, open_or_create_project_draft, put_draft, record_write_outcomes,
    remove_draft, revert_draft_promotion, schedule_draft_write, schedule_sidebar_write,
    schedule_thread_text_write, set_sidebar, take_due_writes,
};
use raktar_app::storage::{FileStateStore, LocalStateStore};

const ENVIRONMENT_ID: &str = "env-1";
const PROJECT_ID: &str = "project-1";
const OTHER_PROJECT_ID: &str = "project-2";
const THREAD_ID: &str = "thread-1";
const DRAFT_ID: &str = "draft-1";
const MESSAGE_ID: &str = "message-1";
const CREATED_AT_MS: i64 = 1_700_000_000_000;
const VISITED_AT_MS: i64 = 1_700_000_500_000;
const START_MS: i64 = 10_000;
const SIDEBAR_DELAY_MS: i64 = 500;
const DRAFT_DELAY_MS: i64 = 300;
const LATER_CHANGE_MS: i64 = 10_200;

fn empty_draft(id: &str) -> Draft {
    Draft {
        draft_id: id.to_string(),
        environment_id: ENVIRONMENT_ID.to_string(),
        project_id: PROJECT_ID.to_string(),
        created_at_ms: CREATED_AT_MS,
        text: String::new(),
        configured_provider: None,
        model: None,
        permission_mode: None,
        promotion_target: None,
        first_message_id: None,
        promotion_started_this_run: false,
    }
}

fn draft(id: &str, text: &str) -> Draft {
    let mut draft = empty_draft(id);
    draft.text = text.to_string();
    draft
}

fn promotion_target() -> PromotionTarget {
    PromotionTarget {
        environment_id: ENVIRONMENT_ID.to_string(),
        thread_id: THREAD_ID.to_string(),
    }
}

#[test]
fn sidebar_defaults_are_empty_and_projects_expand_by_default() {
    let sidebar = SidebarState::default();
    assert!(sidebar.expanded_projects.is_empty());
    assert!(sidebar.project_order.is_empty());
    assert!(sidebar.last_visit_times.is_empty());
    assert!(sidebar.is_project_expanded(PROJECT_ID));
    let sidebar = sidebar
        .set_project_expanded(PROJECT_ID, false)
        .set_project_expanded(OTHER_PROJECT_ID, true);
    assert!(!sidebar.is_project_expanded(PROJECT_ID));
    assert!(sidebar.is_project_expanded(OTHER_PROJECT_ID));
}

#[test]
fn sidebar_state_holds_project_order_and_last_visit_times() {
    let order = vec![OTHER_PROJECT_ID.to_string(), PROJECT_ID.to_string()];
    let sidebar = SidebarState::new()
        .set_project_order(order.clone())
        .record_thread_visit(THREAD_ID, VISITED_AT_MS);
    assert_eq!(sidebar.project_order, order);
    assert_eq!(
        sidebar.last_visit_times.get(THREAD_ID),
        Some(&VISITED_AT_MS)
    );
}

#[test]
fn local_state_applies_a_new_sidebar_without_changing_the_input() {
    let original = LocalState::default();
    let sidebar = SidebarState::new()
        .set_project_expanded(PROJECT_ID, false)
        .set_project_order(vec![PROJECT_ID.to_string()])
        .record_thread_visit(THREAD_ID, VISITED_AT_MS);
    let next = set_sidebar(original.clone(), sidebar.clone());
    assert_eq!(next.sidebar, sidebar);
    assert_eq!(original.sidebar, SidebarState::default());
}

#[test]
fn draft_with_text_is_kept() {
    let stored = draft(DRAFT_ID, "hello world");
    let state = put_draft(LocalState::default(), stored.clone());
    assert_eq!(state.drafts.get(DRAFT_ID), Some(&stored));
    assert_eq!(state.drafts.len(), 1);
}

#[test]
fn draft_with_a_stored_choice_is_kept() {
    let mut provider = empty_draft("draft-provider");
    provider.configured_provider = Some("provider-1".to_string());
    let mut model = empty_draft("draft-model");
    model.model = Some("model-1".to_string());
    let mut permission = empty_draft("draft-permission");
    permission.permission_mode = Some("ask".to_string());
    let state = put_draft(LocalState::default(), provider);
    let state = put_draft(state, model);
    let state = put_draft(state, permission);
    assert_eq!(
        state.drafts.keys().map(String::as_str).collect::<Vec<_>>(),
        vec!["draft-model", "draft-permission", "draft-provider"]
    );
}

#[test]
fn draft_with_no_text_and_no_stored_choice_is_not_kept() {
    let state = put_draft(LocalState::default(), empty_draft(DRAFT_ID));
    assert!(state.drafts.is_empty());
    let state = put_draft(LocalState::default(), draft(DRAFT_ID, "temporary"));
    let state = put_draft(state, empty_draft(DRAFT_ID));
    assert!(state.drafts.is_empty());
}

#[test]
fn a_given_target_links_a_draft_to_its_thread_and_keeps_it() {
    let state = put_draft(LocalState::default(), draft(DRAFT_ID, "hello"));
    let state = link_draft_for_send(state, DRAFT_ID, promotion_target(), MESSAGE_ID);
    let target = state
        .drafts
        .get(DRAFT_ID)
        .and_then(|draft| draft.promotion_target.as_ref());
    assert_eq!(target, Some(&promotion_target()));
    assert_eq!(
        state
            .drafts
            .get(DRAFT_ID)
            .and_then(|draft| draft.first_message_id.as_deref()),
        Some(MESSAGE_ID)
    );
    let state = complete_draft_promotion(state, DRAFT_ID);
    assert!(state.drafts.is_empty());
}

#[test]
fn removing_or_reverting_a_draft_follows_the_send_state_rules() {
    let state = put_draft(LocalState::default(), draft(DRAFT_ID, "hello"));
    let state = link_draft_for_send(state, DRAFT_ID, promotion_target(), MESSAGE_ID);
    let state = revert_draft_promotion(state, DRAFT_ID);
    assert!(
        state
            .drafts
            .get(DRAFT_ID)
            .is_some_and(|draft| draft.promotion_target.is_none())
    );

    let mut choice_only = empty_draft("draft-choice");
    choice_only.configured_provider = Some("provider-1".to_string());
    let state = put_draft(state, choice_only);
    let state = link_draft_for_send(state, "draft-choice", promotion_target(), MESSAGE_ID);
    let state = revert_draft_promotion(state, "draft-choice");
    assert!(state.drafts.contains_key("draft-choice"));

    let mut promoting = empty_draft("draft-empty");
    promoting.promotion_target = Some(promotion_target());
    let state = put_draft(LocalState::default(), promoting);
    assert!(state.drafts.contains_key("draft-empty"));
    let state = revert_draft_promotion(state, "draft-empty");
    assert!(state.drafts.is_empty());

    let state = put_draft(LocalState::default(), draft(DRAFT_ID, "hello"));
    let state = remove_draft(state, DRAFT_ID);
    assert!(!state.drafts.contains_key(DRAFT_ID));
}

#[test]
fn write_delays_match_the_spec_and_apply_to_the_last_change() {
    let schedule = schedule_sidebar_write(WriteSchedule::default(), START_MS);
    assert_eq!(
        schedule.sidebar_due_at_ms(),
        Some(START_MS + SIDEBAR_DELAY_MS)
    );
    let schedule = schedule_sidebar_write(schedule, LATER_CHANGE_MS);
    assert_eq!(
        schedule.sidebar_due_at_ms(),
        Some(LATER_CHANGE_MS + SIDEBAR_DELAY_MS)
    );
    let (schedule, due) = take_due_writes(schedule, LATER_CHANGE_MS + SIDEBAR_DELAY_MS - 1);
    assert!(!due.any());
    assert!(schedule.has_pending());
    let (schedule, due) = take_due_writes(schedule, LATER_CHANGE_MS + SIDEBAR_DELAY_MS);
    assert!(due.sidebar);
    assert!(!due.drafts);
    assert!(!schedule.has_pending());
}

#[test]
fn draft_writes_are_due_after_300ms_of_the_last_change() {
    let schedule = schedule_draft_write(WriteSchedule::default(), START_MS);
    assert_eq!(schedule.drafts_due_at_ms(), Some(START_MS + DRAFT_DELAY_MS));
    let (schedule, due) = take_due_writes(schedule, START_MS + DRAFT_DELAY_MS - 1);
    assert!(!due.any());
    let (schedule, due) = take_due_writes(schedule, START_MS + DRAFT_DELAY_MS);
    assert!(due.drafts);
    assert!(!due.sidebar);
    assert!(!schedule.has_pending());
}

#[test]
fn sidebar_and_draft_deadlines_stay_independent() {
    let schedule = schedule_sidebar_write(WriteSchedule::default(), START_MS);
    let schedule = schedule_draft_write(schedule, START_MS);
    let (schedule, due) = take_due_writes(schedule, START_MS + DRAFT_DELAY_MS);
    assert!(!due.sidebar);
    assert!(due.drafts);
    assert_eq!(
        schedule.sidebar_due_at_ms(),
        Some(START_MS + SIDEBAR_DELAY_MS)
    );
    assert_eq!(schedule.drafts_due_at_ms(), None);
    let (schedule, due) = take_due_writes(schedule, START_MS + SIDEBAR_DELAY_MS);
    assert!(due.sidebar);
    assert!(!due.drafts);
    assert!(!schedule.has_pending());
}

#[test]
fn flush_returns_each_pending_write_and_clears_the_schedule() {
    let schedule = schedule_sidebar_write(WriteSchedule::default(), START_MS);
    let schedule = schedule_draft_write(schedule, START_MS);
    let (schedule, due) = flush_writes(schedule);
    assert!(due.sidebar);
    assert!(due.drafts);
    assert!(!due.thread_texts);
    assert!(!schedule.has_pending());
    let (_schedule, due) = flush_writes(schedule);
    assert!(!due.any());
}

#[test]
fn b27_b166_thread_text_writes_wait_300ms_and_flush_with_all_changes() {
    let schedule = schedule_thread_text_write(WriteSchedule::default(), START_MS);
    assert_eq!(
        schedule.thread_texts_due_at_ms(),
        Some(START_MS + THREAD_TEXT_WRITE_DELAY_MS)
    );
    let (schedule, due) = take_due_writes(schedule, START_MS + THREAD_TEXT_WRITE_DELAY_MS - 1);
    assert!(!due.any());
    let (schedule, due) = take_due_writes(schedule, START_MS + THREAD_TEXT_WRITE_DELAY_MS);
    assert!(due.thread_texts);
    assert!(!due.sidebar);
    assert!(!due.drafts);
    assert!(!schedule.has_pending());
    let schedule = schedule_sidebar_write(WriteSchedule::default(), START_MS);
    let schedule = schedule_draft_write(schedule, START_MS);
    let schedule = schedule_thread_text_write(schedule, START_MS);
    let (schedule, due) = flush_writes(schedule);
    assert!(due.sidebar && due.drafts && due.thread_texts);
    assert!(!schedule.has_pending());
}

#[test]
fn spec14_b25_sidebar_open_defaults_to_true_and_stores_each_choice() {
    let sidebar = SidebarState::default();
    assert!(sidebar.is_sidebar_open());
    let closed = sidebar.set_sidebar_open(false);
    assert!(!closed.is_sidebar_open());
    let opened = closed.clone().set_sidebar_open(true);
    assert!(opened.is_sidebar_open());
    assert!(!closed.is_sidebar_open());
}

#[test]
fn spec14_e12_failed_writes_retry_after_the_delay_and_keep_pending_deadlines() {
    let failed = DueWrites {
        sidebar: true,
        drafts: false,
        thread_texts: true,
        last_choice: false,
    };
    let (retried, notify) = record_write_outcomes(
        WriteSchedule::default(),
        DueWrites::default(),
        failed,
        START_MS,
    );
    assert!(!notify.any());
    assert_eq!(
        retried.sidebar_due_at_ms(),
        Some(START_MS + LOCAL_STATE_RETRY_DELAY_MS)
    );
    assert_eq!(retried.drafts_due_at_ms(), None);
    assert_eq!(
        retried.thread_texts_due_at_ms(),
        Some(START_MS + LOCAL_STATE_RETRY_DELAY_MS)
    );
    let pending = schedule_sidebar_write(WriteSchedule::default(), START_MS + 100);
    let (kept, notify) =
        record_write_outcomes(pending, DueWrites::default(), failed, START_MS + 200);
    assert!(!notify.any());
    assert_eq!(
        kept.sidebar_due_at_ms(),
        Some(START_MS + 100 + SIDEBAR_DELAY_MS)
    );
    let (clean, notify) = record_write_outcomes(
        WriteSchedule::default(),
        DueWrites::default(),
        DueWrites::default(),
        START_MS,
    );
    assert!(!notify.any());
    assert!(!clean.has_pending());
}

#[test]
fn spec14_e12_retry_limit_notifies_once_and_keeps_slow_retries_until_success() {
    let failed = DueWrites {
        drafts: true,
        ..DueWrites::default()
    };
    let written = DueWrites {
        drafts: true,
        ..DueWrites::default()
    };
    let mut schedule = schedule_draft_write(WriteSchedule::default(), START_MS);
    let mut now = START_MS + DRAFT_DELAY_MS;
    assert_eq!(schedule.max_due_at_ms(), Some(now));
    for _ in 0..LOCAL_STATE_RETRY_LIMIT {
        let (next, due) = take_due_writes(schedule, now);
        assert!(due.drafts);
        let (retried, notify) = record_write_outcomes(next, DueWrites::default(), failed, now);
        assert!(!notify.any());
        now += LOCAL_STATE_RETRY_DELAY_MS;
        assert_eq!(retried.drafts_due_at_ms(), Some(now));
        schedule = retried;
    }
    let (next, due) = take_due_writes(schedule, now);
    assert!(due.drafts);
    let (slow, notify) = record_write_outcomes(next, DueWrites::default(), failed, now);
    assert!(notify.drafts && !notify.sidebar);
    assert!(slow.has_pending());
    assert_eq!(
        slow.drafts_due_at_ms(),
        Some(now + LOCAL_STATE_SLOW_RETRY_DELAY_MS)
    );
    let (_, flushed) = flush_writes(slow);
    assert!(flushed.drafts);
    let edited = schedule_draft_write(slow, now + 10);
    assert_eq!(edited.drafts_due_at_ms(), Some(now + 10 + DRAFT_DELAY_MS));
    let (after_edit, due) = take_due_writes(edited, now + 10 + DRAFT_DELAY_MS);
    assert!(due.drafts);
    let (still_slow, second_notify) = record_write_outcomes(
        after_edit,
        DueWrites::default(),
        failed,
        now + 10 + DRAFT_DELAY_MS,
    );
    assert!(!second_notify.any());
    let slow_due = now + 10 + DRAFT_DELAY_MS + LOCAL_STATE_SLOW_RETRY_DELAY_MS;
    assert_eq!(still_slow.drafts_due_at_ms(), Some(slow_due));
    let (after_slow, due) = take_due_writes(still_slow, slow_due);
    assert!(due.drafts);
    let (reset, _) = record_write_outcomes(after_slow, written, DueWrites::default(), slow_due);
    let (retried, notify_after_reset) =
        record_write_outcomes(reset, DueWrites::default(), failed, slow_due);
    assert!(!notify_after_reset.any());
    assert_eq!(
        retried.drafts_due_at_ms(),
        Some(slow_due + LOCAL_STATE_RETRY_DELAY_MS)
    );
}

#[test]
fn spec14_e12_success_resets_retry_count_and_allows_second_notice() {
    let failed = DueWrites {
        sidebar: true,
        ..DueWrites::default()
    };
    let written = DueWrites {
        sidebar: true,
        ..DueWrites::default()
    };
    let mut schedule = WriteSchedule::default();
    let mut now = START_MS;
    for _ in 0..=LOCAL_STATE_RETRY_LIMIT {
        let (next, _) = record_write_outcomes(schedule, DueWrites::default(), failed, now);
        now = next.sidebar_due_at_ms().expect("pending retry");
        let (next, _) = take_due_writes(next, now);
        schedule = next;
    }
    let (mut reset, notify) = record_write_outcomes(schedule, written, DueWrites::default(), now);
    assert!(!notify.any());
    let mut notices = 0_usize;
    for _ in 0..=LOCAL_STATE_RETRY_LIMIT {
        let (next, alert) = record_write_outcomes(reset, DueWrites::default(), failed, now);
        if alert.sidebar {
            notices += 1;
        }
        now = next.sidebar_due_at_ms().expect("pending retry");
        let (next, _) = take_due_writes(next, now);
        reset = next;
    }
    assert_eq!(notices, 1);
}

#[test]
fn b41_b17_home_opens_a_new_empty_project_draft_with_the_default_mode() {
    let (state, draft) = open_or_create_project_draft(
        LocalState::default(),
        ENVIRONMENT_ID,
        PROJECT_ID,
        CREATED_AT_MS,
        || Ok(DRAFT_ID.to_string()),
    )
    .expect("open draft");
    assert_eq!(draft.draft_id, DRAFT_ID);
    assert_eq!(draft.environment_id, ENVIRONMENT_ID);
    assert_eq!(draft.project_id, PROJECT_ID);
    assert_eq!(draft.created_at_ms, CREATED_AT_MS);
    assert!(draft.text.is_empty());
    assert_eq!(draft.permission_mode, None);
    assert_eq!(state.drafts.get(DRAFT_ID), Some(&draft));
}

#[test]
fn b41_b17_home_reuses_an_empty_draft_of_the_same_project() {
    let mut existing = empty_draft("draft-existing");
    existing.permission_mode = Some("ask_first".to_string());
    existing.created_at_ms = CREATED_AT_MS - 500;
    let state = put_draft(LocalState::default(), existing.clone());
    let (next, draft) = open_or_create_project_draft(
        state.clone(),
        ENVIRONMENT_ID,
        PROJECT_ID,
        CREATED_AT_MS,
        || Err(IdError::RandomSourceFailed),
    )
    .expect("reuse draft");
    assert_eq!(draft, existing);
    assert_eq!(next, state);
    assert_eq!(next.drafts.len(), 1);
}

#[test]
fn b41_b17_home_makes_a_draft_for_another_project_and_skips_nonempty_drafts() {
    let state = put_draft(LocalState::default(), draft("draft-text", "hello"));
    let mut promoting = empty_draft("draft-promoting");
    promoting.promotion_target = Some(promotion_target());
    let state = put_draft(state, promoting);
    let (next, created) =
        open_or_create_project_draft(state, ENVIRONMENT_ID, PROJECT_ID, CREATED_AT_MS, || {
            Ok(DRAFT_ID.to_string())
        })
        .expect("open draft");
    assert_eq!(created.draft_id, DRAFT_ID);
    assert!(next.drafts.contains_key("draft-text"));
    assert!(next.drafts.contains_key("draft-promoting"));
    assert!(next.drafts.contains_key(DRAFT_ID));
    let (other, other_draft) = open_or_create_project_draft(
        next,
        ENVIRONMENT_ID,
        OTHER_PROJECT_ID,
        CREATED_AT_MS + 1,
        || Ok("draft-other".to_string()),
    )
    .expect("open other draft");
    assert_eq!(other_draft.project_id, OTHER_PROJECT_ID);
    assert_eq!(other.drafts.len(), 4);
}

#[test]
fn b41_home_draft_open_reports_an_id_error_and_a_missing_environment() {
    let original = LocalState::default();
    let error = open_or_create_project_draft(
        original.clone(),
        ENVIRONMENT_ID,
        PROJECT_ID,
        CREATED_AT_MS,
        || Err(IdError::RandomSourceFailed),
    )
    .expect_err("id error");
    assert_eq!(error, DraftOpenError::Identity(IdError::RandomSourceFailed));
    assert_eq!(error.tag(), "id-random-failed");
    assert!(!error.message().is_empty());
    let missing =
        open_or_create_project_draft(original.clone(), " ", PROJECT_ID, CREATED_AT_MS, || {
            Ok(DRAFT_ID.to_string())
        })
        .expect_err("missing environment");
    assert_eq!(missing, DraftOpenError::MissingEnvironment);
    assert_eq!(missing.tag(), "draft-environment-missing");
    assert_eq!(original, LocalState::default());
}

#[test]
fn w2_empty_draft_is_pruned_on_load_and_a_chosen_mode_draft_is_reused() {
    let path = std::env::temp_dir().join(format!(
        "raktar-app-local-state-{}-{}",
        std::process::id(),
        CREATED_AT_MS
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create temp dir");
    let store = FileStateStore::new(&path);
    let (state, draft) = open_or_create_project_draft(
        LocalState::default(),
        ENVIRONMENT_ID,
        PROJECT_ID,
        CREATED_AT_MS,
        || Ok(DRAFT_ID.to_string()),
    )
    .expect("open draft");
    assert_eq!(draft.permission_mode, None);
    store.save_drafts(&state.drafts).expect("save empty draft");
    assert!(!store.load_state().drafts.contains_key(DRAFT_ID));
    let mut chosen = empty_draft("draft-chosen");
    chosen.permission_mode = Some("ask_first".to_string());
    let state = put_draft(LocalState::default(), chosen.clone());
    store.save_drafts(&state.drafts).expect("save chosen draft");
    let loaded = store.load_state();
    assert_eq!(loaded.drafts.get("draft-chosen"), Some(&chosen));
    let (_, reopened) =
        open_or_create_project_draft(loaded, ENVIRONMENT_ID, PROJECT_ID, CREATED_AT_MS, || {
            Err(IdError::RandomSourceFailed)
        })
        .expect("reuse chosen draft");
    assert_eq!(reopened.draft_id, "draft-chosen");
    let _ = std::fs::remove_dir_all(&path);
}
