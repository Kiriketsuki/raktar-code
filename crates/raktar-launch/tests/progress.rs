use std::io::Cursor;

use raktar_launch::{
    MAX_MIGRATION_PROGRESS_REPORT_BYTES, MIGRATING_STATE, MigrationProgressReport, ProgressError,
    ReadinessReport, ServerReport, ServerReportError, read_migration_progress_report,
    read_server_report, write_migration_progress_report, write_readiness_report,
};

#[test]
fn migration_progress_report_round_trips() {
    let report = MigrationProgressReport::migrating(1);
    assert_eq!(report.state, MIGRATING_STATE);
    let mut bytes = Vec::new();
    write_migration_progress_report(&mut bytes, &report).expect("write progress report");
    assert!(bytes.ends_with(b"\n"));
    assert!(bytes.len() <= MAX_MIGRATION_PROGRESS_REPORT_BYTES);
    let read = read_migration_progress_report(Cursor::new(bytes)).expect("read progress report");
    assert_eq!(read, report);
}

#[test]
fn migration_progress_report_rejects_bad_lines() {
    assert_eq!(
        read_migration_progress_report(Cursor::new(Vec::new())),
        Err(ProgressError::Malformed)
    );
    assert_eq!(
        read_migration_progress_report(Cursor::new(b"not json\n".to_vec())),
        Err(ProgressError::Malformed)
    );
    assert_eq!(
        read_migration_progress_report(Cursor::new(
            b"{\"protocol_version\":1,\"state\":\"ready\"}\n".to_vec()
        )),
        Err(ProgressError::InvalidField("state"))
    );
    let mut oversize = vec![b'x'; MAX_MIGRATION_PROGRESS_REPORT_BYTES + 1];
    oversize.push(b'\n');
    assert_eq!(
        read_migration_progress_report(Cursor::new(oversize)),
        Err(ProgressError::TooLarge)
    );
}

#[test]
fn server_stream_reads_progress_then_readiness() {
    let progress = MigrationProgressReport::migrating(1);
    let ready = ReadinessReport::ready(1);
    let mut stream = Vec::new();
    write_migration_progress_report(&mut stream, &progress).expect("write progress");
    write_migration_progress_report(&mut stream, &progress).expect("write progress");
    write_readiness_report(&mut stream, &ready).expect("write readiness");
    let mut cursor = Cursor::new(stream);
    for _ in 0..2 {
        assert_eq!(
            read_server_report(&mut cursor).expect("read progress"),
            Some(ServerReport::MigrationProgress(progress.clone()))
        );
    }
    assert_eq!(
        read_server_report(&mut cursor).expect("read readiness"),
        Some(ServerReport::Readiness(ready))
    );
    assert_eq!(read_server_report(&mut cursor).expect("end"), None);
}

#[test]
fn server_stream_rejects_malformed_and_unknown_state() {
    assert_eq!(
        read_server_report(Cursor::new(b"not json\n".to_vec())),
        Err(ServerReportError::Malformed)
    );
    assert_eq!(
        read_server_report(Cursor::new(
            b"{\"protocol_version\":1,\"state\":\"other\"}\n".to_vec()
        )),
        Err(ServerReportError::InvalidField("state"))
    );
    assert_eq!(
        read_server_report(Cursor::new(
            b"{\"protocol_version\":1,\"state\":\"ready\",\"extra\":1}\n".to_vec()
        )),
        Err(ServerReportError::Malformed)
    );
}
