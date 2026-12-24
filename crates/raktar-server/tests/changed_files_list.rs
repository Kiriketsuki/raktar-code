mod common;
mod conversation_support;
mod engine_support;
mod provider_worker_support;
mod turn_support;

use conversation_support::{RunningServer, THREAD_ID};
use engine_support::{fake_agent_path, workspace_folder};
use provider_worker_support::{
    WorkerRig, agent_settings, args, fast_config, save_agent, start_rig, stop_rig,
};
use raktar_core::{ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST, DeliveryChoice, THREAD_STATUS_COMPLETED};
use raktar_messages::{
    ActivityItemRecord, ApprovalDecision, RequestAnswer, RequestAnswerReply, Value, record_field,
};
use raktar_server::thread_parts::ThreadProjection;
use serde_json::Value as JsonValue;

const THREAD: &str = "thread-1";
const FILE_CHANGE_TYPE: &str = "file_change";
const CHANGED_FILES_FIELD: &str = "changed_files";
const MAX_LIST: usize = 256;

fn changed_files(item: &ActivityItemRecord) -> Option<Vec<String>> {
    match record_field(&item.body, CHANGED_FILES_FIELD) {
        Ok(Value::List(values)) => Some(
            values
                .iter()
                .map(|value| match value {
                    Value::Text(text) => text.clone(),
                    other => panic!("changed file is no text: {other:?}"),
                })
                .collect(),
        ),
        Ok(other) => panic!("changed files is no list: {other:?}"),
        Err(_) => None,
    }
}

fn single_file_change(projection: &ThreadProjection) -> &ActivityItemRecord {
    let mut items: Vec<&ActivityItemRecord> = projection
        .items
        .iter()
        .filter(|item| item.item_type == FILE_CHANGE_TYPE)
        .collect();
    assert_eq!(items.len(), 1, "one file change item");
    items.remove(0)
}

async fn save_script(rig: &WorkerRig, arguments: Vec<String>) {
    save_agent(
        rig,
        "cmd-agent",
        agent_settings(&fake_agent_path(), &arguments),
    )
    .await;
}

async fn start_run(rig: &WorkerRig, text: &str) -> String {
    turn_support::send_run_id(
        &rig.system.handle(),
        "cmd-send-1",
        THREAD,
        "message-1",
        text,
        DeliveryChoice::Automatic,
    )
    .await
}

async fn wait_completed(rig: &WorkerRig, run_id: &str) -> ThreadProjection {
    turn_support::wait_run_status(rig, THREAD, run_id, THREAD_STATUS_COMPLETED).await
}

async fn seed_worker(name: &str, mode: &str) -> WorkerRig {
    let rig = start_rig(name, fast_config()).await;
    turn_support::seed_ready_with_mode(&rig, "project-1", THREAD, mode).await;
    rig
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and A83: two files, one outside the project, stay once in agent order.
async fn a83_two_files_one_outside_project_listed_once_in_order() {
    let rig = seed_worker("changed-files-two", "unrestricted").await;
    let inside = rig.workspace.join("inside.txt");
    let outside = rig.home.path.join("outside.txt");
    let inside_text = inside.to_string_lossy().into_owned();
    let outside_text = outside.to_string_lossy().into_owned();
    let locations = format!("{inside_text}|{outside_text}|{inside_text}");
    save_script(
        &rig,
        args(&[
            "--turn-script",
            "full",
            "--tool-call-kind",
            "edit",
            "--tool-call-locations",
            &locations,
            "--permission-earlier-paths",
            &inside_text,
        ]),
    )
    .await;
    let run_id = start_run(&rig, "turn").await;
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), Some(vec![inside_text, outside_text]));
    assert!(rig.workers.snapshot().approvals.is_empty());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and A83: a final update with text only keeps the files of the call.
async fn b213_text_only_final_update_keeps_list_with_by_hand() {
    let rig = seed_worker("changed-files-by-hand", "unrestricted").await;
    let sessions = rig.home.path.join("by-hand-sessions");
    let by_hand = format!("--by-hand={}", sessions.display());
    save_script(&rig, args(&[&by_hand])).await;
    let run_id = start_run(&rig, "file").await;
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), Some(vec!["notes.md".to_owned()]));
    assert!(
        turn_support::body_text(item, "output")
            .is_some_and(|text| text.contains("Added one line to notes.md."))
    );
    assert!(rig.workspace.join("notes.md").is_file());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and A83: Ask first holds update and request paths in the item list.
async fn b213_ask_first_lists_update_and_request_paths() {
    let rig = seed_worker("changed-files-ask-first", "ask_first").await;
    let first = rig.workspace.join("first.txt");
    let second = rig.workspace.join("second.txt");
    let first_text = first.to_string_lossy().into_owned();
    let second_text = second.to_string_lossy().into_owned();
    save_script(
        &rig,
        args(&[
            "--turn-script",
            "full",
            "--tool-call-kind",
            "edit",
            "--tool-call-locations",
            &first_text,
            "--permission-kind",
            "edit",
            "--permission-locations",
            &second_text,
        ]),
    )
    .await;
    let run_id = start_run(&rig, "turn").await;
    let projection = turn_support::wait_projection(&rig, THREAD, |projection| {
        !projection.pending_requests.is_empty()
            && projection.items.iter().any(|item| {
                item.item_type == FILE_CHANGE_TYPE
                    && changed_files(item).is_some_and(|files| files.len() == 2)
            })
    })
    .await;
    let request_id = projection.pending_requests[0].request_id.clone();
    let row = projection
        .items
        .iter()
        .find(|item| item.item_type == ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
        .expect("request row");
    let detail = match record_field(&row.body, "detail") {
        Ok(Value::Text(text)) => text,
        other => panic!("unexpected detail: {other:?}"),
    };
    assert!(
        detail.as_str().contains(first_text.as_str()),
        "detail: {detail}"
    );
    assert!(
        detail.as_str().contains(second_text.as_str()),
        "detail: {detail}"
    );
    let reply = rig
        .workers
        .answer_request(RequestAnswer {
            request_id,
            decision: ApprovalDecision::Approve,
        })
        .await;
    assert_eq!(reply, RequestAnswerReply::Answered);
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), Some(vec![first_text, second_text]));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and A83: the list leaves out a path that makes the paths unknown.
async fn b213_unknown_path_form_is_left_out_of_list() {
    let rig = seed_worker("changed-files-unknown", "unrestricted").await;
    save_script(
        &rig,
        args(&[
            "--turn-script",
            "full",
            "--tool-call-kind",
            "edit",
            "--tool-call-locations",
            "a.txt|~/x",
        ]),
    )
    .await;
    let run_id = start_run(&rig, "turn").await;
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), Some(vec!["a.txt".to_owned()]));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and B194: a path only in newPath gives the item no list.
async fn b213_new_path_only_has_no_list() {
    let rig = seed_worker("changed-files-new-path", "unrestricted").await;
    let input = serde_json::json!({
        "newPath": rig.workspace.join("new.txt").to_string_lossy(),
    })
    .to_string();
    save_script(
        &rig,
        args(&[
            "--turn-script",
            "full",
            "--tool-call-kind",
            "edit",
            "--permission-input-json",
            &input,
        ]),
    )
    .await;
    let run_id = start_run(&rig, "turn").await;
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), None);
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and A83: a call with 300 paths lists only the first 256.
async fn b213_more_than_256_paths_lists_first_256() {
    let rig = seed_worker("changed-files-limit", "unrestricted").await;
    let paths: Vec<String> = (0..300).map(|index| format!("file-{index}.txt")).collect();
    let locations = paths.join("|");
    save_script(
        &rig,
        args(&[
            "--turn-script",
            "full",
            "--tool-call-kind",
            "edit",
            "--tool-call-locations",
            &locations,
        ]),
    )
    .await;
    let run_id = start_run(&rig, "turn").await;
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), Some(paths[..MAX_LIST].to_vec()));
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and A83: a call under Unrestricted lists its files with no card.
async fn a83_unrestricted_call_has_list_with_no_card() {
    let rig = seed_worker("changed-files-unrestricted", "unrestricted").await;
    save_script(
        &rig,
        args(&[
            "--turn-script",
            "full",
            "--tool-call-kind",
            "edit",
            "--tool-call-locations",
            "a.txt",
        ]),
    )
    .await;
    let run_id = start_run(&rig, "turn").await;
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), Some(vec!["a.txt".to_owned()]));
    assert!(projection.pending_requests.is_empty());
    assert!(
        projection
            .items
            .iter()
            .all(|item| item.item_type != ACTIVITY_ITEM_TYPE_APPROVAL_REQUEST)
    );
    assert!(rig.workers.snapshot().approvals.is_empty());
    stop_rig(rig).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
// Spec 05 B213 and A83: a file change with no path gives the item no list.
async fn a83_file_change_with_no_path_has_no_list() {
    let rig = seed_worker("changed-files-no-path", "unrestricted").await;
    save_script(
        &rig,
        args(&["--turn-script", "full", "--tool-call-kind", "edit"]),
    )
    .await;
    let run_id = start_run(&rig, "turn").await;
    let projection = wait_completed(&rig, &run_id).await;
    let item = single_file_change(&projection);
    assert_eq!(changed_files(item), None);
    stop_rig(rig).await;
}

fn projection_changed_files(projection: &JsonValue) -> Vec<Vec<String>> {
    projection["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["type"] == FILE_CHANGE_TYPE)
        .map(|item| match item["body"].get(CHANGED_FILES_FIELD) {
            Some(JsonValue::Array(values)) => values
                .iter()
                .map(|value| value.as_str().expect("path text").to_owned())
                .collect(),
            None => Vec::new(),
            Some(other) => panic!("unexpected changed_files: {other:?}"),
        })
        .collect()
}

#[test]
// Spec 05 B213 and A83: a server restart reads the same list.
fn b213_restart_server_reads_same_list() {
    let home = common::TempHome::new("changed-files-restart");
    let workspace = workspace_folder(&home);
    let mut server = RunningServer::start(&home);
    server.configure_agent(
        "cmd-agent",
        &fake_agent_path(),
        &[
            "--turn-script",
            "full",
            "--tool-call-kind",
            "edit",
            "--tool-call-locations",
            "a.txt",
        ],
    );
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, "cmd-send-1", "message-1", "turn");
    let before = conversation_support::thread_projection(server.port, &server.session, THREAD_ID);
    let files_before = projection_changed_files(&before);
    assert_eq!(files_before, vec![vec!["a.txt".to_owned()]]);
    server.stop_in_order();

    let server = RunningServer::start(&home);
    let after = conversation_support::thread_projection(server.port, &server.session, THREAD_ID);
    assert_eq!(projection_changed_files(&after), files_before);
    server.stop_in_order();
}
