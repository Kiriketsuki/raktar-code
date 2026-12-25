//! Real-server timeline view tests for plan rows. Spec 11 B18, B19, B63, A18, A25 and 05 B25.

#[path = "support/plan_real_server.rs"]
mod harness;
mod support;

use std::fs;
use std::path::PathBuf;

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use harness::{
    FOLD_RUN_PREFIX, GATE_DIR_NAME, STAGE_1_DONE, STAGE_2_DONE, STAGE_2_GO, STAGE_3_GO,
    STATUS_COMPLETED, Session, TOOL_DETAIL_PREFIX, TOOL_DISCLOSURE_PREFIX, TOOL_HEADER_PREFIX,
    TOOL_ROW_PREFIX, TempHome, element_aria_fields, find_plan_item, first_run_status, gated_args,
    plan_steps_len, start_session, timeline_ids, wait_and_open_plan_row, wait_gate_file,
    write_gate,
};
use raktar_app::plan_row::{plan_detail, plan_summary};
use serde_json::Value;

const SCRIPT_FOUR_REMOVED: &str = "plan-four-removed";
const SCRIPT_FOUR_THEN_EMPTY: &str = "plan-four-then-empty";
const SCRIPT_FOUR_THEN_CANCELLED: &str = "plan-four-then-cancelled";
const SCRIPT_EMPTY: &str = "plan-empty";
const SCRIPT_FIRST_CANCELLED: &str = "plan-first-cancelled";
const STEP_ONE: &str = "Step one done";
const STEP_TWO: &str = "Step two running";
const STEP_THREE: &str = "Step three pending";
const STEP_FOUR: &str = "Step four pending";
const PLAN_COUNT_LABEL: &str = "Plan: 1 of 4 steps done";
const PLAN_ZERO_LABEL: &str = "Plan: 0 of 0 steps done";
const ROLE_GROUP: &str = "Group";
const KEY_ENTER: &str = "enter";
const KEY_SPACE: &str = "space";

fn assert_four_step_row_open(visual: &mut VisualTestContext, plan_id: &str, plan_item: &Value) {
    let tree = support::a11y_tree(visual);
    let (_, label) = element_aria_fields(&tree, &format!("{TOOL_HEADER_PREFIX}{plan_id}"))
        .expect("plan row header node");
    let label = label.expect("plan row header label");
    assert!(
        label.contains(PLAN_COUNT_LABEL),
        "unexpected label: {label}"
    );
    assert!(label.contains(STEP_TWO), "missing current step: {label}");
    assert!(support::bounds_of(visual, &format!("{TOOL_DETAIL_PREFIX}{plan_id}")).is_some());
    let summary = plan_summary(plan_item).expect("plan summary");
    assert_eq!((summary.done, summary.total), (1, 4));
    assert_eq!(summary.current.as_deref(), Some(STEP_TWO));
    let detail = plan_detail(plan_item).expect("plan detail");
    for expected in [STEP_ONE, STEP_TWO, STEP_THREE, STEP_FOUR] {
        assert!(detail.contains(expected), "missing {expected} in {detail}");
    }
}

fn assert_zero_of_zero_cannot_open(visual: &mut VisualTestContext, plan_id: &str) {
    let header_id = format!("{TOOL_HEADER_PREFIX}{plan_id}");
    let detail_id = format!("{TOOL_DETAIL_PREFIX}{plan_id}");
    let header = support::bounds_of(visual, &header_id).expect("zero of zero plan header");
    assert!(support::bounds_of(visual, &format!("{TOOL_DISCLOSURE_PREFIX}{plan_id}")).is_none());
    assert!(support::bounds_of(visual, &detail_id).is_none());
    visual.simulate_click(header.center(), Modifiers::default());
    support::draw(visual);
    assert!(support::bounds_of(visual, &detail_id).is_none());
    for key in [KEY_ENTER, KEY_SPACE] {
        support::press(visual, key);
        support::draw(visual);
        assert!(support::bounds_of(visual, &detail_id).is_none());
    }
    let tree = support::a11y_tree(visual);
    let (role, label) = element_aria_fields(&tree, &header_id).expect("zero of zero header node");
    assert_eq!(role.as_deref(), Some(ROLE_GROUP));
    assert_eq!(label.as_deref(), Some(PLAN_ZERO_LABEL));
    assert!(!tree.contains(STEP_TWO), "unexpected old step in a11y tree");
}

fn start_gated_four_step_session(
    cx: &mut TestAppContext,
    name: &str,
    script: &str,
) -> (TempHome, PathBuf, Session, String) {
    let home = TempHome::new(name);
    let gate_dir = home.path().join(GATE_DIR_NAME);
    fs::create_dir_all(&gate_dir).expect("create gate dir");
    let mut session = start_session(cx, &home, &gated_args(script, &gate_dir));
    session.send_start_message();
    wait_gate_file(&gate_dir.join(STAGE_1_DONE));
    let plan_id = wait_and_open_plan_row(&mut session);
    let before = session
        .latest_projection
        .as_ref()
        .and_then(find_plan_item)
        .expect("plan before update")
        .clone();
    assert_four_step_row_open(&mut session.visual, &plan_id, &before);
    (home, gate_dir, session, plan_id)
}

#[gpui::test]
fn b63_b19_a18_a25_real_server_empty_update_shows_zero_of_zero_and_stays_below_final(
    cx: &mut TestAppContext,
) {
    let (_home, gate_dir, mut session, plan_id) =
        start_gated_four_step_session(cx, "four-empty", SCRIPT_FOUR_THEN_EMPTY);
    write_gate(&gate_dir, STAGE_2_GO);
    wait_gate_file(&gate_dir.join(STAGE_2_DONE));
    session.wait_pumped("empty steps on plan item", |session| {
        session.latest_projection.as_ref().and_then(plan_steps_len) == Some(0)
    });
    assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
    write_gate(&gate_dir, STAGE_3_GO);
    session.wait_pumped("run completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(first_run_status)
            == Some(STATUS_COMPLETED)
    });
    assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
    session.shutdown();
}

#[gpui::test]
fn b63_b19_a18_real_server_all_cancelled_shows_zero_of_zero_and_folds(cx: &mut TestAppContext) {
    let (_home, gate_dir, mut session, plan_id) =
        start_gated_four_step_session(cx, "four-cancelled", SCRIPT_FOUR_THEN_CANCELLED);
    write_gate(&gate_dir, STAGE_2_GO);
    wait_gate_file(&gate_dir.join(STAGE_2_DONE));
    session.wait_pumped("all-cancelled plan completed", |session| {
        session.latest_projection.as_ref().and_then(plan_steps_len) == Some(0)
            && session
                .latest_projection
                .as_ref()
                .and_then(find_plan_item)
                .and_then(|plan| plan.get("status"))
                .and_then(Value::as_str)
                == Some(STATUS_COMPLETED)
    });
    assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
    write_gate(&gate_dir, STAGE_3_GO);
    session.wait_pumped("run completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(first_run_status)
            == Some(STATUS_COMPLETED)
    });
    assert!(
        support::bounds_of(&mut session.visual, &format!("{TOOL_ROW_PREFIX}{plan_id}")).is_none()
    );
    assert!(
        timeline_ids(&mut session)
            .iter()
            .any(|id| id.starts_with(FOLD_RUN_PREFIX))
    );
    session.shutdown();
}

#[gpui::test]
fn b63_a18_real_server_removed_plan_keeps_row_counts_and_open_detail(cx: &mut TestAppContext) {
    let (_home, gate_dir, mut session, plan_id) =
        start_gated_four_step_session(cx, "four-removed", SCRIPT_FOUR_REMOVED);
    write_gate(&gate_dir, STAGE_2_GO);
    wait_gate_file(&gate_dir.join(STAGE_2_DONE));
    session.wait_pumped("removed plan status completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(find_plan_item)
            .and_then(|plan| plan.get("status"))
            .and_then(Value::as_str)
            == Some(STATUS_COMPLETED)
    });
    let after = session
        .latest_projection
        .as_ref()
        .and_then(find_plan_item)
        .expect("plan after removal")
        .clone();
    assert_four_step_row_open(&mut session.visual, &plan_id, &after);
    write_gate(&gate_dir, STAGE_3_GO);
    session.wait_pumped("run completed", |session| {
        session
            .latest_projection
            .as_ref()
            .and_then(first_run_status)
            == Some(STATUS_COMPLETED)
    });
    assert!(
        support::bounds_of(&mut session.visual, &format!("{TOOL_ROW_PREFIX}{plan_id}")).is_none()
    );
    assert!(
        timeline_ids(&mut session)
            .iter()
            .any(|id| id.starts_with(FOLD_RUN_PREFIX))
    );
    session.shutdown();
}

#[gpui::test]
fn b63_b19_real_server_initial_empty_and_cancelled_plans_show_zero_of_zero(
    cx: &mut TestAppContext,
) {
    for (name, script) in [
        ("initial-empty", SCRIPT_EMPTY),
        ("initial-cancelled", SCRIPT_FIRST_CANCELLED),
    ] {
        let home = TempHome::new(name);
        let args = vec!["--turn-script".to_string(), script.to_string()];
        let mut session = start_session(cx, &home, &args);
        session.send_start_message();
        session.wait_pumped("scripted run completed", |session| {
            session
                .latest_projection
                .as_ref()
                .and_then(first_run_status)
                == Some(STATUS_COMPLETED)
        });
        let plan_id = session
            .latest_projection
            .as_ref()
            .and_then(find_plan_item)
            .and_then(|plan| plan.get("item_id"))
            .and_then(Value::as_str)
            .expect("plan item id")
            .to_string();
        assert!(
            support::bounds_of(&mut session.visual, &format!("{TOOL_ROW_PREFIX}{plan_id}"))
                .is_none()
        );
        session.open_run_folds();
        assert_zero_of_zero_cannot_open(&mut session.visual, &plan_id);
        session.shutdown();
    }
}
