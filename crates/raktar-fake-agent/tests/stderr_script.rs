use std::process::Command;

const EXPECTED_EXIT_CODE: i32 = 7;
const EXPECTED_EXIT_CODE_ARG: &str = "7";
const FLOOD_BYTES: usize = 8192;
const FLOOD_BYTES_ARG: &str = "8192";
const FLOOD_MARKER: &str = "STDERR_FLOOD_MARKER_466 payload line\n";

#[test]
fn fail_stderr_writes_chunks_and_accepts_secret_passthrough_flags() {
    let output = Command::new(env!("CARGO_BIN_EXE_raktar-fake-agent"))
        .args([
            "--fail-stderr",
            "chunk-one-",
            "--fail-stderr",
            "chunk-two",
            "--token=token-val",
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

#[test]
fn stderr_flood_bytes_writes_requested_bytes_without_exiting_early() {
    let output = Command::new(env!("CARGO_BIN_EXE_raktar-fake-agent"))
        .args(["--stderr-flood-bytes", FLOOD_BYTES_ARG])
        .output()
        .expect("run fake agent");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.stderr.len() >= FLOOD_BYTES,
        "expected at least {FLOOD_BYTES} bytes, got {}",
        output.stderr.len()
    );
    assert!(stderr.starts_with(FLOOD_MARKER));
    assert!(stderr.ends_with(FLOOD_MARKER));
}
