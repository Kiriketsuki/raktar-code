use raktar_app::client_ids::{
    IdError, MAX_CLIENT_ID_CHARS, new_command_id, new_draft_id, new_message_id, new_project_id,
    new_thread_id, random_id_source,
};

const FIXED_RANDOM: &str = "0123456789abcdef0123456789abcdef";
const RANDOM_HEX_CHARS: usize = 32;

fn fixed_source() -> Result<String, IdError> {
    Ok(FIXED_RANDOM.to_string())
}

#[test]
fn b167_ids_come_from_the_supplied_id_source() {
    assert_eq!(
        new_message_id(fixed_source).expect("message id"),
        format!("message-{FIXED_RANDOM}")
    );
    assert_eq!(
        new_thread_id(fixed_source).expect("thread id"),
        format!("thread-{FIXED_RANDOM}")
    );
    assert_eq!(
        new_command_id(fixed_source).expect("command id"),
        format!("command-{FIXED_RANDOM}")
    );
    assert_eq!(
        new_project_id(fixed_source).expect("project id"),
        format!("project-{FIXED_RANDOM}")
    );
    assert_eq!(
        new_draft_id(fixed_source).expect("draft id"),
        format!("draft-{FIXED_RANDOM}")
    );
}

#[test]
fn b167_an_id_source_failure_returns_an_error_value() {
    let failing = || -> Result<String, IdError> { Err(IdError::RandomSourceFailed) };
    let error = new_thread_id(failing).expect_err("source failure");
    assert_eq!(error, IdError::RandomSourceFailed);
    assert_eq!(error.tag(), "id-random-failed");
    assert!(!error.message().is_empty());
    assert!(!error.to_string().is_empty());
}

#[test]
fn b189_generated_ids_stay_within_the_client_limit() {
    let max_source_len = MAX_CLIENT_ID_CHARS - "message-".len();
    let long = "a".repeat(max_source_len);
    let id = new_message_id(|| Ok(long.clone())).expect("id at the limit");
    assert_eq!(id.encode_utf16().count(), MAX_CLIENT_ID_CHARS);
    let too_long = "a".repeat(max_source_len + 1);
    let error = new_message_id(|| Ok(too_long.clone())).expect_err("id over the limit");
    assert_eq!(error, IdError::TooLong);
    assert_eq!(error.tag(), "id-too-long");
}

#[test]
fn b167_the_os_id_source_gives_random_hex_text_of_fixed_size() {
    let first = random_id_source().expect("first random id");
    let second = random_id_source().expect("second random id");
    assert_eq!(first.len(), RANDOM_HEX_CHARS);
    assert!(first.chars().all(|character| character.is_ascii_hexdigit()));
    assert_ne!(first, second);
}
