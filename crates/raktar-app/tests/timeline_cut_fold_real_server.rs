//! Real-server window test for cut-work and split folds across steer restart. Spec 11 A26.

#[path = "support/steer_fold_harness.rs"]
mod harness;
mod support;

use gpui::TestAppContext;
use harness::{FIRST_MESSAGE_ID, Harness, start_harness};
use raktar_app::fold_texts::{CUT_WORK_LABEL, cut_work_key, run_key, split_run_key};
use serde_json::Value;

const STEER_TEXT: &str = "Change direction";
const CMD_ONE_TITLE: &str = "Run first command";
const CMD_TWO_TITLE: &str = "Run second command";
const CMD_THREE_TITLE: &str = "Run third command";
const FINAL_TEXT: &str = "Steer finished.";
const STATE_CLOSED: &str = "Closed";
const STATE_OPEN: &str = "Open";
const FOLD_ROW_PREFIX: &str = "timeline-fold-row-";
const TOOL_ROW_PREFIX: &str = "timeline-tool-row-";
const MESSAGE_ROW_PREFIX: &str = "timeline-row-";
const RUN_ENDED_AFTER_PREFIX: &str = "Run ended after ";
const WORKED_FOR_PREFIX: &str = "Worked for ";
const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 3600;

struct FirstAttemptIds {
    run_id: String,
    attempt_id: String,
    cmd_one_id: String,
    cmd_two_id: String,
}

fn fold_selector(key: &str) -> String {
    format!("{FOLD_ROW_PREFIX}{key}")
}

fn tool_selector(item_id: &str) -> String {
    format!("{TOOL_ROW_PREFIX}{item_id}")
}

fn message_selector(item_id: &str) -> String {
    format!("{MESSAGE_ROW_PREFIX}{item_id}")
}

fn run_status<'a>(projection: &'a Value, run_id: &str) -> Option<&'a str> {
    projection
        .get("runs")?
        .as_array()?
        .iter()
        .find(|run| run.get("run_id").and_then(Value::as_str) == Some(run_id))?
        .get("status")
        .and_then(Value::as_str)
}

fn is_working_status(status: &str) -> bool {
    status == "starting" || status == "running"
}

fn command_item<'a>(projection: &'a Value, title: &str) -> Option<&'a Value> {
    projection.get("items")?.as_array()?.iter().find(|item| {
        item.get("type").and_then(Value::as_str) == Some("command")
            && item
                .get("body")
                .and_then(|body| body.get("title"))
                .and_then(Value::as_str)
                == Some(title)
    })
}

fn item_id_of(item: &Value) -> Option<String> {
    item.get("item_id")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn first_attempt_ids(projection: &Value) -> Option<FirstAttemptIds> {
    let cmd_one = command_item(projection, CMD_ONE_TITLE)?;
    if cmd_one.get("status").and_then(Value::as_str) != Some("completed") {
        return None;
    }
    let cmd_two = command_item(projection, CMD_TWO_TITLE)?;
    let run_id = cmd_one.get("run_id").and_then(Value::as_str)?.to_string();
    if !is_working_status(run_status(projection, &run_id)?) {
        return None;
    }
    let attempt_id = cmd_one
        .get("attempt_id")
        .and_then(Value::as_str)?
        .to_string();
    Some(FirstAttemptIds {
        run_id,
        attempt_id,
        cmd_one_id: item_id_of(cmd_one)?,
        cmd_two_id: item_id_of(cmd_two)?,
    })
}

fn send_start_and_wait_attempt_one(harness: &mut Harness) -> FirstAttemptIds {
    harness.send_start_message();
    let mut captured = None;
    harness.wait_pumped("first attempt commands", |harness| {
        let Some(ids) = harness
            .latest_projection
            .as_ref()
            .and_then(first_attempt_ids)
        else {
            return false;
        };
        captured = Some(ids);
        true
    });
    captured.expect("first attempt ids")
}

fn message_item<'a>(
    projection: &'a Value,
    role: &str,
    text: &str,
    contains: bool,
) -> Option<&'a Value> {
    projection.get("items")?.as_array()?.iter().find(|item| {
        let body = item.get("body");
        let role_ok = body.and_then(|b| b.get("role")).and_then(Value::as_str) == Some(role);
        let text_val = body.and_then(|b| b.get("text")).and_then(Value::as_str);
        let text_ok = if contains {
            text_val.is_some_and(|value| value.contains(text))
        } else {
            text_val == Some(text)
        };
        item.get("type").and_then(Value::as_str) == Some("message") && role_ok && text_ok
    })
}

fn user_message_id(projection: &Value, text: &str) -> Option<String> {
    message_item(projection, "user", text, false).and_then(item_id_of)
}

fn final_assistant_id(projection: &Value, text: &str) -> Option<String> {
    message_item(projection, "assistant", text, true).and_then(item_id_of)
}

fn find_button_node(tree: &str, matches_label: impl Fn(&str) -> bool) -> Option<Value> {
    let root: Value = serde_json::from_str(tree).ok()?;
    let nodes = root.get("nodes")?.as_object()?;
    nodes
        .values()
        .find(|node| {
            node.get("aria")
                .and_then(|aria| aria.get("label"))
                .and_then(Value::as_str)
                .is_some_and(&matches_label)
        })
        .cloned()
}

fn parse_duration_part(part: &str) -> Option<(&str, u64)> {
    part.strip_suffix('h')
        .map(|value| (value, SECONDS_PER_HOUR))
        .or_else(|| {
            part.strip_suffix('m')
                .map(|value| (value, SECONDS_PER_MINUTE))
        })
        .or_else(|| part.strip_suffix('s').map(|value| (value, 1)))
}

fn parse_duration_seconds(text: &str) -> Option<u64> {
    let mut total = 0_u64;
    let mut matched = false;
    for part in text.split_whitespace() {
        let (digits, factor) = parse_duration_part(part)?;
        let count = digits.parse::<u64>().ok()?;
        total = total.checked_add(count.checked_mul(factor)?)?;
        matched = true;
    }
    matched.then_some(total)
}

fn assert_fold_button_state(
    tree: &str,
    description: &str,
    matches_label: impl Fn(&str) -> bool,
    expected: &str,
    other: &str,
) -> String {
    let node = find_button_node(tree, matches_label)
        .unwrap_or_else(|| panic!("missing fold button {description}"));
    let label = node
        .get("aria")
        .and_then(|aria| aria.get("label"))
        .and_then(Value::as_str)
        .expect("fold aria label")
        .to_string();
    let text = node.to_string();
    assert!(
        text.to_ascii_lowercase().contains("button"),
        "expected button role for {description}: {text}"
    );
    assert!(
        text.contains(&format!("\"{expected}\"")) && !text.contains(&format!("\"{other}\"")),
        "expected state {expected} for {description}: {text}"
    );
    label
}

fn assert_cut_fold_toggles_while_running(
    harness: &mut Harness,
    cut_selector: &str,
    cmd_one_selector: &str,
    cmd_two_selector: &str,
) {
    let closed_tree = support::a11y_tree(&mut harness.visual);
    assert_fold_button_state(
        &closed_tree,
        CUT_WORK_LABEL,
        |label| label == CUT_WORK_LABEL,
        STATE_CLOSED,
        STATE_OPEN,
    );
    assert!(!harness.has_selector(cmd_one_selector));
    assert!(!harness.has_selector(cmd_two_selector));

    harness.click_selector(cut_selector);
    assert!(harness.has_selector(cmd_one_selector));
    assert!(harness.has_selector(cmd_two_selector));
    let opened_tree = support::a11y_tree(&mut harness.visual);
    assert_fold_button_state(
        &opened_tree,
        CUT_WORK_LABEL,
        |label| label == CUT_WORK_LABEL,
        STATE_OPEN,
        STATE_CLOSED,
    );

    harness.click_selector(cut_selector);
    assert!(!harness.has_selector(cmd_one_selector));
    assert!(!harness.has_selector(cmd_two_selector));
}

fn assert_completed_order_and_durations(
    harness: &mut Harness,
    row_selectors: (&str, &str, &str, &str, &str),
) {
    let (first_sel, run_sel, second_sel, split_sel, final_sel) = row_selectors;
    let first = support::bounds_of(&mut harness.visual, first_sel).expect("first msg bounds");
    let run = support::bounds_of(&mut harness.visual, run_sel).expect("run fold bounds");
    let second = support::bounds_of(&mut harness.visual, second_sel).expect("second msg bounds");
    let split = support::bounds_of(&mut harness.visual, split_sel).expect("split fold bounds");
    let final_row = support::bounds_of(&mut harness.visual, final_sel).expect("final text bounds");
    assert!(first.origin.y < run.origin.y);
    assert!(run.origin.y < second.origin.y);
    assert!(second.origin.y < split.origin.y);
    assert!(split.origin.y < final_row.origin.y);

    let tree = support::a11y_tree(&mut harness.visual);
    assert!(tree.contains(STEER_TEXT), "second message missing");
    assert!(tree.contains(FINAL_TEXT), "final text missing");
    let run_label = assert_fold_button_state(
        &tree,
        "Run ended with duration",
        |label| label.starts_with(RUN_ENDED_AFTER_PREFIX),
        STATE_CLOSED,
        STATE_OPEN,
    );
    let split_label = assert_fold_button_state(
        &tree,
        "Worked with duration",
        |label| label.starts_with(WORKED_FOR_PREFIX),
        STATE_CLOSED,
        STATE_OPEN,
    );
    let run_secs = run_label
        .strip_prefix(RUN_ENDED_AFTER_PREFIX)
        .and_then(parse_duration_seconds)
        .expect("run duration seconds");
    let split_secs = split_label
        .strip_prefix(WORKED_FOR_PREFIX)
        .and_then(parse_duration_seconds)
        .expect("split duration seconds");
    assert!(
        split_secs <= run_secs,
        "split duration {split_secs}s longer than run duration {run_secs}s"
    );
}

fn assert_completed_fold_drilldown(
    harness: &mut Harness,
    run_selector: &str,
    split_selector: &str,
    cut_selector: &str,
    cmd_selectors: (&str, &str, &str),
) {
    let (cmd_one_sel, cmd_two_sel, cmd_three_sel) = cmd_selectors;
    assert!(!harness.has_selector(cmd_three_sel));
    assert!(!harness.has_selector(cut_selector));

    harness.click_selector(split_selector);
    assert!(harness.has_selector(cmd_three_sel));
    assert!(!harness.has_selector(cut_selector));
    let after_split = support::a11y_tree(&mut harness.visual);
    assert_fold_button_state(
        &after_split,
        "Run ended with duration",
        |label| label.starts_with(RUN_ENDED_AFTER_PREFIX),
        STATE_CLOSED,
        STATE_OPEN,
    );

    harness.click_selector(run_selector);
    assert!(harness.has_selector(cut_selector));
    let after_run = support::a11y_tree(&mut harness.visual);
    assert_fold_button_state(
        &after_run,
        CUT_WORK_LABEL,
        |label| label == CUT_WORK_LABEL,
        STATE_CLOSED,
        STATE_OPEN,
    );

    harness.click_selector(cut_selector);
    assert!(harness.has_selector(cmd_one_sel));
    assert!(harness.has_selector(cmd_two_sel));
}

fn wait_cut_fold_while_running(harness: &mut Harness, run_id: &str, cut_sel: &str) -> String {
    let mut steer_msg_id = None;
    harness.wait_pumped("cut-work fold while running", |harness| {
        let Some(projection) = harness.latest_projection.as_ref() else {
            return false;
        };
        let working = run_status(projection, run_id).is_some_and(is_working_status);
        let msg_id = user_message_id(projection, STEER_TEXT);
        if working && msg_id.is_some() && harness.has_selector(cut_sel) {
            steer_msg_id = msg_id;
            return true;
        }
        false
    });
    steer_msg_id.expect("steer message id")
}

fn wait_completed_folds(
    harness: &mut Harness,
    run_id: &str,
    run_sel: &str,
    split_sel: &str,
) -> (String, String) {
    let mut found_ids = None;
    harness.wait_pumped("completed split folds", |harness| {
        let Some(projection) = harness.latest_projection.as_ref() else {
            return false;
        };
        let done = run_status(projection, run_id) == Some("completed");
        let final_id = final_assistant_id(projection, FINAL_TEXT);
        let cmd_id = command_item(projection, CMD_THREE_TITLE).and_then(item_id_of);
        if done
            && let (Some(cmd_id), Some(final_id)) = (cmd_id, final_id)
            && harness.has_selector(run_sel)
            && harness.has_selector(split_sel)
            && harness.has_selector(&message_selector(&final_id))
        {
            found_ids = Some((cmd_id, final_id));
            return true;
        }
        false
    });
    found_ids.expect("cmd-3 and final message ids")
}

#[gpui::test]
fn a26_real_server_steer_cut_work_fold_while_running_and_after_completion(cx: &mut TestAppContext) {
    let mut harness = start_harness(cx);
    let ids = send_start_and_wait_attempt_one(&mut harness);
    let cut_sel = fold_selector(&cut_work_key(&ids.run_id, &ids.attempt_id));
    let cmd_one_sel = tool_selector(&ids.cmd_one_id);
    let cmd_two_sel = tool_selector(&ids.cmd_two_id);
    harness.type_and_send(STEER_TEXT);
    let steer_msg_id = wait_cut_fold_while_running(&mut harness, &ids.run_id, &cut_sel);
    assert_cut_fold_toggles_while_running(&mut harness, &cut_sel, &cmd_one_sel, &cmd_two_sel);
    harness.create_finish_marker();
    let run_sel = fold_selector(&run_key(&ids.run_id));
    let split_sel = fold_selector(&split_run_key(&ids.run_id, &steer_msg_id));
    let (cmd_three_id, final_msg_id) =
        wait_completed_folds(&mut harness, &ids.run_id, &run_sel, &split_sel);
    let first_sel = message_selector(FIRST_MESSAGE_ID);
    let second_sel = message_selector(&steer_msg_id);
    let final_sel = message_selector(&final_msg_id);
    assert_completed_order_and_durations(
        &mut harness,
        (&first_sel, &run_sel, &second_sel, &split_sel, &final_sel),
    );
    let cmd_three_sel = tool_selector(&cmd_three_id);
    assert_completed_fold_drilldown(
        &mut harness,
        &run_sel,
        &split_sel,
        &cut_sel,
        (&cmd_one_sel, &cmd_two_sel, &cmd_three_sel),
    );
    harness.shutdown();
}
