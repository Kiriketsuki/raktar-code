mod common;
mod conversation_support;
mod engine_support;

use common::TempHome;
use conversation_support::{RunningServer, THREAD_ID, thread_projection};
use engine_support::{fake_agent_path, workspace_folder};

#[test]
// Spec 05 B202 and B180: a thread snapshot shows the command text of a command item.
fn b202_b180_command_item_snapshot_shows_the_command_text() {
    let home = TempHome::new("command-item-snapshot");
    let workspace = workspace_folder(&home);
    let binary = fake_agent_path();
    let sessions = home.path.join("by-hand-sessions");
    let by_hand = format!("--by-hand={}", sessions.display());
    let arguments = [by_hand.as_str()];
    let mut server = RunningServer::start(&home);
    server.configure_agent("cmd-agent", &binary, &arguments);
    server.create_project(&workspace);
    server.create_thread();
    let mut thread = server.open_thread();
    thread.send_and_wait_answer(&server, "cmd-send-1", "message-1", "ask");
    let projection = thread_projection(server.port, &server.session, THREAD_ID);
    let item = projection["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["type"] == "command")
        .expect("command item");
    assert_eq!(item["body"]["title"], "Run echo hello");
    assert_eq!(item["body"]["input"], "echo hello");
    server.stop_in_order();
}
