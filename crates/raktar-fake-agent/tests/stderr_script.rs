use std::process::Command;

const EXPECTED_EXIT_CODE: i32 = 7;
const EXPECTED_EXIT_CODE_ARG: &str = "7";

#[test]
fn fail_stderr_writes_chunks_and_accepts_secret_passthrough_flags() {
    let output = Command::new(env!("CARGO_BIN_EXE_raktar-fake-agent"))
        .args([
            "--fail-stderr",
            "chunk-one-",
            "--fail-stderr",
            "chunk-two",
            "--token:YWJj=",
            "--secret:abc=def",
            "--auth:token",
            "secret-val",
            "--use-token",
            "--password",
            "pw-val",
            "--fail-exit-code",
            EXPECTED_EXIT_CODE_ARG,
        ])
        .output()
        .expect("run fake agent");
    assert_eq!(output.status.code(), Some(EXPECTED_EXIT_CODE));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr, "chunk-one-chunk-two");
}
