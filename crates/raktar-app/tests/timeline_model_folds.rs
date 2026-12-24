mod support;
use support::timeline_model::*;

use raktar_app::timeline_folds::{FoldKind, FoldRow};

fn user_message(id: &str, run_id: &str, ordinal: u64, text: &str) -> Value {
    item(
        id,
        run_id,
        ordinal,
        "message",
        "completed",
        json!({"role": "user", "maker": "user", "text": text, "created_at": "t"}),
    )
}

fn assistant_message(id: &str, run_id: &str, ordinal: u64, status: &str, text: &str) -> Value {
    item(
        id,
        run_id,
        ordinal,
        "message",
        status,
        json!({"role": "assistant", "maker": "agent", "text": text, "created_at": "t"}),
    )
}

fn command(id: &str, run_id: &str, ordinal: u64, status: &str) -> Value {
    item(id, run_id, ordinal, "command", status, json!({"title": id}))
}

fn ended_run(id: &str, ordinal: u64, status: &str) -> Value {
    json!({
        "run_id": id,
        "ordinal": ordinal,
        "status": status,
        "user_message_id": format!("u{ordinal}"),
        "started_at": "2026-01-15T17:00:00Z",
        "completed_at": "2026-01-15T17:00:12Z"
    })
}

fn find_fold(rows: &[TimelineRow], kind: FoldKind) -> Option<&FoldRow> {
    rows.iter().find_map(|row| match row {
        TimelineRow::Fold(fold) if fold.kind == kind => Some(fold),
        _ => None,
    })
}

fn with_override(base: &ThreadData, revision: u64, entries: &[Arc<ItemOverride>]) -> ThreadData {
    let mut overrides = ItemOverrides::new();
    for entry in entries {
        overrides.insert(entry.clone());
    }
    let mut data = base.clone();
    data.revision = revision;
    data.item_overrides = Some(Arc::new(overrides));
    data
}

fn replace_entry(entries: &mut Vec<Arc<ItemOverride>>, id: &str, item: Value) {
    let next = Arc::new(ItemOverride {
        item_id: id.to_string(),
        item,
    });
    if let Some(slot) = entries.iter_mut().find(|entry| entry.item_id == id) {
        *slot = next;
    } else {
        entries.push(next);
    }
}

fn folded_base() -> ThreadData {
    thread_data(
        1,
        vec![ended_run("r1", 1, "completed")],
        vec![
            user_message("u1", "r1", 1, "start"),
            command("c1", "r1", 2, "completed"),
            command("c2", "r1", 3, "completed"),
            assistant_message("a1", "r1", 4, "completed", "done"),
        ],
    )
}

fn single_fold_base() -> ThreadData {
    thread_data(
        1,
        vec![ended_run("r1", 1, "completed")],
        vec![
            user_message("u1", "r1", 1, "start"),
            command("c1", "r1", 2, "completed"),
            assistant_message("a1", "r1", 3, "completed", "done"),
        ],
    )
}

fn running_record(id: &str, ordinal: u64, user: &str) -> Value {
    json!({
        "run_id": id, "ordinal": ordinal, "status": "running",
        "user_message_id": user, "started_at": "2026-01-15T17:00:00Z"
    })
}

fn interrupted_record(id: &str, ordinal: u64, user: &str) -> Value {
    json!({
        "run_id": id, "ordinal": ordinal, "status": "interrupted",
        "user_message_id": user, "stopped_by": "person",
        "started_at": "2026-01-15T17:00:00Z", "completed_at": "2026-01-15T17:00:05Z"
    })
}

fn queued_record(id: &str, ordinal: u64, user: &str) -> Value {
    json!({
        "run_id": id, "ordinal": ordinal, "status": "queued",
        "user_message_id": user, "on_hold": true
    })
}

fn open_run_and_group(model: &mut TimelineModel) {
    let run_key = find_fold(model.rows(), FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    model.toggle_fold_key(&run_key);
    let group_key = find_fold(model.rows(), FoldKind::Group)
        .expect("group fold")
        .item_id
        .clone();
    model.toggle_fold_key(&group_key);
}

#[allow(clippy::too_many_arguments)]
fn apply_update(
    short: &mut TimelineModel,
    full: &mut TimelineModel,
    base: &ThreadData,
    runs: &[Value],
    entries: &mut Vec<Arc<ItemOverride>>,
    items: &mut [Value],
    revision: u64,
    id: &str,
    next_item: Value,
) {
    replace_entry(entries, id, next_item.clone());
    if let Some(slot) = items
        .iter_mut()
        .find(|value| value.get("item_id").and_then(Value::as_str) == Some(id))
    {
        *slot = next_item;
    }
    let short_data = with_override(base, revision, entries);
    short.apply_thread_data(Some(&short_data));
    let full_data = thread_data(revision, runs.to_vec(), items.to_vec());
    full.apply_thread_data(Some(&full_data));
}
#[test]
fn b20_new_run_closes_the_previous_fold_once() {
    let base = single_fold_base();
    let mut model = model_with(base.clone());
    let key = find_fold(model.rows(), FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    assert!(model.toggle_fold_key(&key));
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
    let mut items = vec![
        user_message("u1", "r1", 1, "start"),
        command("c1", "r1", 2, "completed"),
        assistant_message("a1", "r1", 3, "completed", "done"),
        user_message("u2", "r2", 4, "second"),
    ];
    let new_run = json!({"run_id": "r2", "ordinal": 2, "status": "running"});
    let data = thread_data(
        2,
        vec![ended_run("r1", 1, "completed"), new_run.clone()],
        items.clone(),
    );
    model.apply_thread_data(Some(&data));
    assert!(!model.is_fold_open(&key));
    assert!(!model.rows().iter().any(|row| row.item_id() == "c1"));
    assert!(model.toggle_fold_key(&key));
    items.push(assistant_message("s2", "r2", 5, "running", "stream"));
    let later = thread_data(3, vec![ended_run("r1", 1, "completed"), new_run], items);
    model.apply_thread_data(Some(&later));
    assert!(model.is_fold_open(&key));
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
}

#[test]
fn s4_newest_stopped_run_does_not_fold() {
    let data = thread_data(
        1,
        vec![interrupted_record("r1", 1, "u1")],
        vec![
            user_message("u1", "r1", 1, "start"),
            command("c1", "r1", 2, "completed"),
            assistant_message("a1", "r1", 3, "interrupted", "partial"),
        ],
    );
    let model = model_with(data);
    assert!(find_fold(model.rows(), FoldKind::Run).is_none());
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
    assert!(
        model
            .rows()
            .iter()
            .any(|row| row.item_id() == "run-stop:r1")
    );
}

#[test]
fn s4_older_stopped_run_folds_closed_when_a_newer_run_starts() {
    let data = thread_data(
        1,
        vec![
            interrupted_record("r1", 1, "u1"),
            running_record("r2", 2, "u2"),
        ],
        vec![
            user_message("u1", "r1", 1, "start"),
            command("c1", "r1", 2, "completed"),
            assistant_message("a1", "r1", 3, "interrupted", "partial"),
            user_message("u2", "r2", 4, "next"),
        ],
    );
    let mut model = model_with(data);
    let key = find_fold(model.rows(), FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    let fold = find_fold(model.rows(), FoldKind::Run).expect("run fold");
    assert_eq!(fold.label, "Stopped by a person after 5s");
    assert!(!model.is_fold_open(&key));
    assert!(!model.rows().iter().any(|row| row.item_id() == "c1"));
    assert!(model.toggle_fold_key(&key));
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
}

#[test]
fn b25_open_folds_and_tool_rows_share_the_kept_place_store() {
    let data = single_fold_base();
    let mut model = model_with(data.clone());
    let key = find_fold(model.rows(), FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    assert!(model.toggle_fold_key(&key));
    model.toggle_open_row("c1");
    model.leave_thread("m5", Some(1), -4);
    let saved = model.kept_places().get("t1").expect("place");
    assert!(saved.open_folds.contains(&key));
    assert!(saved.open_rows.contains("c1"));
    model.open_thread(Some("t2".to_string()));
    model.open_thread(Some("t1".to_string()));
    assert!(model.is_fold_open(&key));
    assert!(model.is_row_open("c1"));
    model.apply_thread_data(Some(&data));
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
}

#[test]
fn b18_b20_short_way_and_full_way_give_the_same_rows() {
    let base = folded_base();
    let runs = vec![ended_run("r1", 1, "completed")];
    let base_items = vec![
        user_message("u1", "r1", 1, "start"),
        command("c1", "r1", 2, "completed"),
        command("c2", "r1", 3, "completed"),
        assistant_message("a1", "r1", 4, "completed", "start"),
    ];
    let updates = [
        ("a1", assistant_message("a1", "r1", 4, "completed", "one")),
        ("a1", assistant_message("a1", "r1", 4, "completed", "two")),
        ("c1", command("c1", "r1", 2, "completed")),
        ("a1", assistant_message("a1", "r1", 4, "completed", "three")),
    ];
    for open in [false, true] {
        let mut short = model_with(base.clone());
        let mut full = model_with(base.clone());
        if open {
            open_run_and_group(&mut short);
            open_run_and_group(&mut full);
        }
        let mut entries: Vec<Arc<ItemOverride>> = Vec::new();
        let mut items = base_items.clone();
        for (step, (id, next_item)) in updates.iter().cloned().enumerate() {
            let revision = u64::try_from(step).unwrap_or(0) + 2;
            apply_update(
                &mut short,
                &mut full,
                &base,
                &runs,
                &mut entries,
                &mut items,
                revision,
                id,
                next_item,
            );
            assert_eq!(short.rows(), full.rows(), "open {open}, step {step}");
        }
    }
}

fn l8_run(status: &str, completed: Option<&str>) -> Value {
    let mut run = json!({
        "run_id": "r1", "ordinal": 1, "status": status, "user_message_id": "u1",
        "started_at": "2026-01-15T17:00:00Z"
    });
    if let Some(completed) = completed {
        run["completed_at"] = json!(completed);
    }
    run
}

fn l8_items(
    thought: &str,
    thought_status: &str,
    command_status: &str,
    stream: Option<(&str, &str)>,
) -> Vec<Value> {
    let mut items = vec![
        user_message("u1", "r1", 1, "start"),
        item(
            "t1",
            "r1",
            2,
            "reasoning",
            thought_status,
            json!({"text": thought}),
        ),
        command("c1", "r1", 3, command_status),
    ];
    if let Some((status, text)) = stream {
        items.push(assistant_message("a1", "r1", 4, status, text));
    }
    items
}

fn l8_overridden(data: &ThreadData, revision: u64, id: &str, item: Value) -> ThreadData {
    let mut overrides = ItemOverrides::new();
    overrides.insert(Arc::new(ItemOverride {
        item_id: id.to_string(),
        item,
    }));
    let mut next = data.clone();
    next.revision = revision;
    next.item_overrides = Some(Arc::new(overrides));
    next
}

fn assert_same(short: &TimelineModel, full: &TimelineModel, label: &str) {
    assert_eq!(short.rows(), full.rows(), "{label}");
    assert_eq!(short.fold_owners(), full.fold_owners(), "{label}");
}

#[test]
fn l8_sequence_short_and_full_keep_rows_and_owners() {
    let run = l8_run("running", None);
    let base = thread_data(
        1,
        vec![run.clone()],
        l8_items("Check.", "completed", "running", None),
    );
    let mut short = model_with(base.clone());
    let mut full = model_with(base.clone());
    let key = find_fold(short.rows(), FoldKind::Group)
        .expect("group")
        .item_id
        .clone();
    short.toggle_fold_key(&key);
    full.toggle_fold_key(&key);
    let mut entries = l8_fail_and_grow(&mut short, &mut full, &base, &run, &key);
    l8_run_after_group(&mut short, &mut full, &mut entries, &run);
    l8_end_and_new_run(&mut short, &mut full);
}

fn l8_fail_and_grow(
    short: &mut TimelineModel,
    full: &mut TimelineModel,
    base: &ThreadData,
    run: &Value,
    key: &str,
) -> Vec<Arc<ItemOverride>> {
    let failed = command("c1", "r1", 3, "failed");
    short.apply_thread_data(Some(&l8_overridden(base, 2, "c1", failed.clone())));
    full.apply_thread_data(Some(&thread_data(
        2,
        vec![run.clone()],
        l8_items("Check.", "completed", "failed", None),
    )));
    assert_same(short, full, "call fails");
    short.toggle_fold_key(key);
    full.toggle_fold_key(key);
    let grown = item(
        "t1",
        "r1",
        2,
        "reasoning",
        "running",
        json!({"text": "Check more."}),
    );
    let entries = vec![
        Arc::new(ItemOverride {
            item_id: "c1".to_string(),
            item: failed,
        }),
        Arc::new(ItemOverride {
            item_id: "t1".to_string(),
            item: grown.clone(),
        }),
    ];
    short.apply_thread_data(Some(&with_override(base, 3, &entries)));
    full.apply_thread_data(Some(&thread_data(
        3,
        vec![run.clone()],
        vec![
            user_message("u1", "r1", 1, "start"),
            grown,
            command("c1", "r1", 3, "failed"),
        ],
    )));
    assert_same(short, full, "thought grows");
    entries
}

fn l8_run_after_group(
    short: &mut TimelineModel,
    full: &mut TimelineModel,
    entries: &mut Vec<Arc<ItemOverride>>,
    run: &Value,
) {
    let placeholder = thread_data(
        4,
        vec![run.clone()],
        l8_items("Check more.", "running", "failed", Some(("completed", ""))),
    );
    let started = assistant_message("a1", "r1", 4, "running", "part");
    replace_entry(entries, "a1", started.clone());
    short.apply_thread_data(Some(&with_override(&placeholder, 4, entries)));
    let full_items = l8_items(
        "Check more.",
        "running",
        "failed",
        Some(("running", "part")),
    );
    full.apply_thread_data(Some(&thread_data(4, vec![run.clone()], full_items)));
    assert_same(short, full, "text starts to stream");
}

fn l8_end_and_new_run(short: &mut TimelineModel, full: &mut TimelineModel) {
    let ended = l8_run("completed", Some("2026-01-15T17:00:12Z"));
    let done = assistant_message("a1", "r1", 4, "completed", "part done");
    let placeholder = thread_data(
        5,
        vec![ended.clone()],
        l8_items(
            "Check more.",
            "running",
            "failed",
            Some(("running", "part")),
        ),
    );
    short.apply_thread_data(Some(&l8_overridden(&placeholder, 5, "a1", done.clone())));
    let full_items = l8_items(
        "Check more.",
        "running",
        "failed",
        Some(("completed", "part done")),
    );
    full.apply_thread_data(Some(&thread_data(5, vec![ended.clone()], full_items)));
    assert_same(short, full, "run ends");
    let next_run = json!({"run_id": "r2", "ordinal": 2, "status": "running",
        "user_message_id": "u2", "started_at": "2026-01-15T17:00:13Z"});
    let mut short_items = l8_items(
        "Check more.",
        "running",
        "failed",
        Some(("completed", "part done")),
    );
    short_items.push(user_message("u2", "r2", 5, "next"));
    let short_data = thread_data(6, vec![ended.clone(), next_run.clone()], short_items);
    short.apply_thread_data(Some(&short_data));
    let mut full_items = l8_items(
        "Check more.",
        "running",
        "failed",
        Some(("completed", "part done")),
    );
    full_items.push(user_message("u2", "r2", 5, "next"));
    full.apply_thread_data(Some(&thread_data(6, vec![ended, next_run], full_items)));
    assert_same(short, full, "new run");
}

#[test]
fn l1_set_early_keeps_the_run_fold_and_the_closed_group() {
    let data = folded_base();
    let mut model = model_with(data);
    let run_key = find_fold(model.rows(), FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    model.toggle_fold_key(&run_key);
    let group_key = find_fold(model.rows(), FoldKind::Group)
        .expect("group fold")
        .item_id
        .clone();
    assert_eq!(model.fold_anchor("c1"), Some(group_key.as_str()));
    let early = EarlyMessage {
        message_id: "early".to_string(),
        text: "hi".to_string(),
        created_at: None,
    };
    assert!(model.set_early(Some(early.clone())));
    assert_eq!(
        find_fold(model.rows(), FoldKind::Run).map(|fold| fold.item_id.clone()),
        Some(run_key.clone())
    );
    assert_eq!(
        find_fold(model.rows(), FoldKind::Group).map(|fold| fold.item_id.clone()),
        Some(group_key.clone())
    );
    assert_eq!(model.fold_anchor("c1"), Some(group_key.as_str()));
    assert!(model.set_early(None));
    assert_eq!(
        find_fold(model.rows(), FoldKind::Run).map(|fold| fold.item_id.clone()),
        Some(run_key)
    );
    assert_eq!(
        find_fold(model.rows(), FoldKind::Group).map(|fold| fold.item_id.clone()),
        Some(group_key)
    );
}

#[test]
fn l5_older_page_migrates_the_open_group_key() {
    let active = vec![run("r1", "running")];
    let current = thread_data(
        1,
        active.clone(),
        vec![
            user_message("u1", "r1", 1, "start"),
            command("c2", "r1", 3, "completed"),
            command("c3", "r1", 4, "completed"),
        ],
    );
    let mut model = model_with(current);
    let old_key = find_fold(model.rows(), FoldKind::Group)
        .expect("group fold")
        .item_id
        .clone();
    assert_eq!(old_key, "fold:group:r1:c2");
    assert!(model.toggle_fold_key(&old_key));
    let older = thread_data(
        2,
        active,
        vec![
            user_message("u1", "r1", 1, "start"),
            command("c1", "r1", 2, "completed"),
            command("c2", "r1", 3, "completed"),
            command("c3", "r1", 4, "completed"),
        ],
    );
    model.apply_thread_data(Some(&older));
    let new_key = find_fold(model.rows(), FoldKind::Group)
        .expect("group fold")
        .item_id
        .clone();
    assert_eq!(new_key, "fold:group:r1:c1");
    assert!(model.is_fold_open(&new_key));
    assert!(!model.is_fold_open(&old_key));
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
}

#[test]
fn stopped_newest_run_waits_for_a_held_queued_run_to_start() {
    let items = vec![
        user_message("u1", "r1", 1, "start"),
        command("c1", "r1", 2, "completed"),
        assistant_message("a1", "r1", 3, "interrupted", "partial"),
        user_message("u2", "r2", 4, "next"),
    ];
    let held = thread_data(
        1,
        vec![
            interrupted_record("r1", 1, "u1"),
            queued_record("r2", 2, "u2"),
        ],
        items.clone(),
    );
    let mut model = model_with(held);
    assert!(find_fold(model.rows(), FoldKind::Run).is_none());
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
    let started = thread_data(
        2,
        vec![
            interrupted_record("r1", 1, "u1"),
            running_record("r2", 2, "u2"),
        ],
        items,
    );
    model.apply_thread_data(Some(&started));
    let fold = find_fold(model.rows(), FoldKind::Run).expect("run fold");
    assert_eq!(fold.label, "Stopped by a person after 5s");
    assert!(!model.is_fold_open(&fold.item_id));
    assert!(!model.rows().iter().any(|row| row.item_id() == "c1"));
}

#[test]
fn a_queued_run_does_not_close_an_open_fold_until_it_starts() {
    let base = single_fold_base();
    let mut model = model_with(base.clone());
    let key = find_fold(model.rows(), FoldKind::Run)
        .expect("run fold")
        .item_id
        .clone();
    assert!(model.toggle_fold_key(&key));
    assert!(model.is_fold_open(&key));
    let items = vec![
        user_message("u1", "r1", 1, "start"),
        command("c1", "r1", 2, "completed"),
        assistant_message("a1", "r1", 3, "completed", "done"),
        user_message("u2", "r2", 4, "next"),
    ];
    let queued = thread_data(
        2,
        vec![
            ended_run("r1", 1, "completed"),
            queued_record("r2", 2, "u2"),
        ],
        items.clone(),
    );
    model.apply_thread_data(Some(&queued));
    assert!(model.is_fold_open(&key));
    assert!(model.rows().iter().any(|row| row.item_id() == "c1"));
    let started = thread_data(
        3,
        vec![
            ended_run("r1", 1, "completed"),
            running_record("r2", 2, "u2"),
        ],
        items,
    );
    model.apply_thread_data(Some(&started));
    assert!(!model.is_fold_open(&key));
    assert!(!model.rows().iter().any(|row| row.item_id() == "c1"));
}

#[test]
fn cancelled_before_start_run_does_not_count_as_newer() {
    let data = thread_data(
        1,
        vec![
            interrupted_record("r1", 1, "u1"),
            json!({
                "run_id": "r2", "ordinal": 2, "status": "cancelled",
                "user_message_id": "u2"
            }),
        ],
        vec![
            user_message("u1", "r1", 1, "start"),
            command("c1", "r1", 2, "completed"),
            assistant_message("a1", "r1", 3, "interrupted", "partial"),
            user_message("u2", "r2", 4, "next"),
        ],
    );
    let model = model_with(data);
    assert!(find_fold(model.rows(), FoldKind::Run).is_none());
}
