use super::*;

#[test]
fn windows_job_fallback_retries_without_job() {
    let result = spawn_with_job_fallback(
        || -> Result<&'static str, IoError> { Err(IoError::other("job refused")) },
        || Ok("child"),
    );
    assert_eq!(result.expect("fallback child"), ("child", true));
}

#[test]
fn windows_job_success_skips_fallback() {
    let result = spawn_with_job_fallback(
        || Ok("child"),
        || -> Result<&'static str, IoError> { panic!("fallback must not run") },
    );
    assert_eq!(result.expect("job child"), ("child", false));
}

#[test]
fn windows_fallback_keeps_job_error_when_plain_spawn_fails() {
    let result = spawn_with_job_fallback::<&'static str>(
        || Err(IoError::other("job refused")),
        || Err(IoError::other("plain failed")),
    );
    let error = result.expect_err("spawn error");
    assert!(error.to_string().contains("job refused"));
}

fn windows_request() -> StartProcess {
    StartProcess {
        program: "cmd.exe".to_string(),
        arguments: vec!["/C".to_string(), "exit 0".to_string()],
        environment: Vec::new(),
        remove_environment: Vec::new(),
        working_folder: "C:\\".to_string(),
    }
}

#[test]
fn windows_creation_flags_wrapper_sets_no_window_without_job_object() {
    let wrapped = build_windows_command(&windows_request(), false);
    let flags = wrapped
        .get_wrap::<CreationFlags>()
        .expect("CreationFlags wrapper");
    assert_eq!(flags.0, CREATE_NO_WINDOW);
    assert_eq!(CREATE_NO_WINDOW, 0x0800_0000);
    assert!(!wrapped.has_wrap::<JobObject>());
}

#[test]
fn windows_creation_flags_wrapper_sets_no_window_with_job_object() {
    let wrapped = build_windows_command(&windows_request(), true);
    let flags = wrapped
        .get_wrap::<CreationFlags>()
        .expect("CreationFlags wrapper");
    assert_eq!(flags.0, CREATE_NO_WINDOW);
    assert!(wrapped.has_wrap::<JobObject>());
}
