//! Repeat of a refused command returns the exact first message. Issue #471.

mod common;

use common::thread_support::{create_thread, rejected_create, setup_ready};

const INVALID_REQUEST_TAG: &str = "invalid-request";
const THREAD_INPUT_LIMIT_MESSAGE: &str = "thread input is outside its limit";

#[tokio::test]
async fn repeat_of_refused_thread_command_keeps_the_thread_message() {
    let (_home, mut system, handle, _) = setup_ready("rejection-repeat-thread").await;
    let first = create_thread(
        &handle,
        "cmd-thread-refused",
        Some("thread-refused"),
        "project-1",
        "   ",
    )
    .await;
    let first_rejection = rejected_create(&first);
    assert_eq!(first_rejection.0, INVALID_REQUEST_TAG);
    assert_eq!(first_rejection.1, THREAD_INPUT_LIMIT_MESSAGE);
    let repeated = create_thread(
        &handle,
        "cmd-thread-refused",
        Some("thread-refused"),
        "project-1",
        "Valid title",
    )
    .await;
    assert!(repeated.repeat);
    assert_eq!(rejected_create(&repeated), first_rejection);
    drop(handle);
    system.shutdown().await;
}
