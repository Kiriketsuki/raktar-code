use std::io::Cursor;

use raktar_launch::{
    MAX_MIGRATION_REPORT_BYTES, MIGRATION_FINISH_STATE, MIGRATION_START_STATE,
    MIGRATION_STEP_STATE, MigrationFinishReport, MigrationReportError, MigrationStartReport,
    MigrationStepReport, ReadinessReport, ServerReport, ServerReportError,
    read_migration_finish_report, read_migration_start_report, read_migration_step_report,
    read_server_report, write_migration_finish_report, write_migration_start_report,
    write_migration_step_report, write_readiness_report,
};

#[test]
fn migration_start_report_round_trips() {
    let report = MigrationStartReport::start(1);
    assert_eq!(report.protocol_version, 1);
    assert_eq!(report.state, MIGRATION_START_STATE);
    let mut bytes = Vec::new();
    write_migration_start_report(&mut bytes, &report).expect("write start report");
    assert!(bytes.ends_with(b"\n"));
    assert!(bytes.len() <= MAX_MIGRATION_REPORT_BYTES);
    let text = std::str::from_utf8(&bytes).expect("start report is utf8");
    assert!(text.contains("\"protocol_version\":1"));
    assert!(text.contains(&format!("\"state\":\"{MIGRATION_START_STATE}\"")));
    let read = read_migration_start_report(Cursor::new(bytes)).expect("read start report");
    assert_eq!(read, report);
}

#[test]
fn migration_step_report_round_trips_with_each_field() {
    for long_step in [false, true] {
        let report = MigrationStepReport::step(1, 2, 3, long_step);
        assert_eq!(report.protocol_version, 1);
        assert_eq!(report.state, MIGRATION_STEP_STATE);
        assert_eq!(report.step_number, 2);
        assert_eq!(report.step_count, 3);
        assert_eq!(report.long_step, long_step);
        let mut bytes = Vec::new();
        write_migration_step_report(&mut bytes, &report).expect("write step report");
        assert!(bytes.ends_with(b"\n"));
        assert!(bytes.len() <= MAX_MIGRATION_REPORT_BYTES);
        let text = std::str::from_utf8(&bytes).expect("step report is utf8");
        assert!(text.contains("\"protocol_version\":1"));
        assert!(text.contains(&format!("\"state\":\"{MIGRATION_STEP_STATE}\"")));
        assert!(text.contains("\"step_number\":2"));
        assert!(text.contains("\"step_count\":3"));
        assert!(text.contains(&format!("\"long_step\":{long_step}")));
        let read = read_migration_step_report(Cursor::new(bytes)).expect("read step report");
        assert_eq!(read, report);
    }
}

#[test]
fn migration_finish_report_round_trips() {
    let report = MigrationFinishReport::finish(1);
    assert_eq!(report.protocol_version, 1);
    assert_eq!(report.state, MIGRATION_FINISH_STATE);
    let mut bytes = Vec::new();
    write_migration_finish_report(&mut bytes, &report).expect("write finish report");
    assert!(bytes.ends_with(b"\n"));
    assert!(bytes.len() <= MAX_MIGRATION_REPORT_BYTES);
    let text = std::str::from_utf8(&bytes).expect("finish report is utf8");
    assert!(text.contains("\"protocol_version\":1"));
    assert!(text.contains(&format!("\"state\":\"{MIGRATION_FINISH_STATE}\"")));
    let read = read_migration_finish_report(Cursor::new(bytes)).expect("read finish report");
    assert_eq!(read, report);
}

#[test]
fn migration_report_writers_reject_invalid_fields() {
    let mut bytes = Vec::new();
    let bad_start = MigrationStartReport {
        protocol_version: 1,
        state: "ready".to_string(),
    };
    assert_eq!(
        write_migration_start_report(&mut bytes, &bad_start),
        Err(MigrationReportError::InvalidField("state"))
    );
    assert!(bytes.is_empty());
    let bad_finish = MigrationFinishReport {
        protocol_version: 1,
        state: MIGRATION_START_STATE.to_string(),
    };
    assert_eq!(
        write_migration_finish_report(&mut bytes, &bad_finish),
        Err(MigrationReportError::InvalidField("state"))
    );
    assert!(bytes.is_empty());
    let bad_state = MigrationStepReport {
        protocol_version: 1,
        state: MIGRATION_START_STATE.to_string(),
        step_number: 1,
        step_count: 1,
        long_step: false,
    };
    assert_eq!(
        write_migration_step_report(&mut bytes, &bad_state),
        Err(MigrationReportError::InvalidField("state"))
    );
    let zero_number = MigrationStepReport::step(1, 0, 1, false);
    assert_eq!(
        write_migration_step_report(&mut bytes, &zero_number),
        Err(MigrationReportError::InvalidField("step_number"))
    );
    let zero_count = MigrationStepReport::step(1, 1, 0, false);
    assert_eq!(
        write_migration_step_report(&mut bytes, &zero_count),
        Err(MigrationReportError::InvalidField("step_count"))
    );
    let past_count = MigrationStepReport::step(1, 2, 1, false);
    assert_eq!(
        write_migration_step_report(&mut bytes, &past_count),
        Err(MigrationReportError::InvalidField("step_number"))
    );
    assert!(bytes.is_empty());
}

#[test]
fn migration_report_readers_reject_bad_lines() {
    assert_eq!(
        read_migration_start_report(Cursor::new(Vec::new())),
        Err(MigrationReportError::Malformed)
    );
    assert_eq!(
        read_migration_start_report(Cursor::new(b"not json\n".to_vec())),
        Err(MigrationReportError::Malformed)
    );
    assert_eq!(
        read_migration_start_report(Cursor::new(
            b"{\"protocol_version\":1,\"state\":\"ready\"}\n".to_vec()
        )),
        Err(MigrationReportError::InvalidField("state"))
    );
    let start_extra =
        format!("{{\"protocol_version\":1,\"state\":\"{MIGRATION_START_STATE}\",\"extra\":1}}\n");
    assert_eq!(
        read_migration_start_report(Cursor::new(start_extra.into_bytes())),
        Err(MigrationReportError::Malformed)
    );
    let zeros = b"{\"protocol_version\":1,\"state\":\"migration-step\",\"step_number\":0,\"step_count\":1,\"long_step\":false}\n";
    assert_eq!(
        read_migration_step_report(Cursor::new(zeros.to_vec())),
        Err(MigrationReportError::InvalidField("step_number"))
    );
    let wrong_type = b"{\"protocol_version\":1,\"state\":\"migration-step\",\"step_number\":1,\"step_count\":\"one\",\"long_step\":false}\n";
    assert_eq!(
        read_migration_step_report(Cursor::new(wrong_type.to_vec())),
        Err(MigrationReportError::Malformed)
    );
    let mut oversize = vec![b'x'; MAX_MIGRATION_REPORT_BYTES + 1];
    oversize.push(b'\n');
    assert_eq!(
        read_migration_start_report(Cursor::new(oversize)),
        Err(MigrationReportError::TooLarge)
    );
}

#[test]
fn server_stream_reads_start_step_finish_then_readiness() {
    let start = MigrationStartReport::start(1);
    let step = MigrationStepReport::step(1, 1, 1, true);
    let finish = MigrationFinishReport::finish(1);
    let ready = ReadinessReport::ready(1, "http://127.0.0.1:28173");
    let mut stream = Vec::new();
    write_migration_start_report(&mut stream, &start).expect("write start");
    write_migration_step_report(&mut stream, &step).expect("write step");
    write_migration_finish_report(&mut stream, &finish).expect("write finish");
    write_readiness_report(&mut stream, &ready).expect("write readiness");
    let mut cursor = Cursor::new(stream);
    assert_eq!(
        read_server_report(&mut cursor).expect("read start"),
        Some(ServerReport::MigrationStart(start))
    );
    assert_eq!(
        read_server_report(&mut cursor).expect("read step"),
        Some(ServerReport::MigrationStep(step))
    );
    assert_eq!(
        read_server_report(&mut cursor).expect("read finish"),
        Some(ServerReport::MigrationFinish(finish))
    );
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
            b"{\"protocol_version\":1,\"state\":\"ready\",\"address\":\"http://127.0.0.1:1\",\"extra\":1}\n".to_vec()
        )),
        Err(ServerReportError::Malformed)
    );
    assert_eq!(
        read_server_report(Cursor::new(
            b"{\"protocol_version\":1,\"state\":\"migration-step\",\"step_number\":2,\"step_count\":1,\"long_step\":false}\n".to_vec()
        )),
        Err(ServerReportError::InvalidField("step_number"))
    );
    assert_eq!(
        read_server_report(Cursor::new(
            b"{\"protocol_version\":1,\"state\":\"migration-step\",\"step_number\":1}\n".to_vec()
        )),
        Err(ServerReportError::Malformed)
    );
}
