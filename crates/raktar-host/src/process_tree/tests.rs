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
