use std::io::{self, Cursor, Read};

use raktar_launch::{
    MAX_READINESS_REPORT_BYTES, READY_STATE, ReadinessError, ReadinessReport,
    read_readiness_report, write_readiness_report,
};

#[test]
fn b164_readiness_round_trip_writes_address_and_reads_report() {
    let report = ReadinessReport::ready(1, "http://127.0.0.1:28173");
    assert_eq!(report.state, READY_STATE);
    assert_eq!(report.address, "http://127.0.0.1:28173");
    let mut bytes = Vec::new();
    write_readiness_report(&mut bytes, &report).expect("write readiness report");
    let text = String::from_utf8(bytes).expect("readiness line is utf8");
    assert_eq!(
        text,
        "{\"protocol_version\":1,\"state\":\"ready\",\"address\":\"http://127.0.0.1:28173\"}\n"
    );
    let parsed = read_readiness_report(Cursor::new(text.as_bytes())).expect("read readiness");
    assert_eq!(parsed, report);
}

#[test]
fn readiness_rejects_missing_field_wrong_type_and_unknown_field() {
    let cases = [
        (
            "{\"state\":\"ready\",\"address\":\"http://127.0.0.1:1\"}\n",
            ReadinessError::Malformed,
        ),
        (
            "{\"protocol_version\":\"1\",\"state\":\"ready\",\"address\":\"http://127.0.0.1:1\"}\n",
            ReadinessError::Malformed,
        ),
        (
            "{\"protocol_version\":1,\"address\":\"http://127.0.0.1:1\"}\n",
            ReadinessError::Malformed,
        ),
        (
            "{\"protocol_version\":1,\"state\":\"ready\"}\n",
            ReadinessError::Malformed,
        ),
        (
            "{\"protocol_version\":1,\"state\":\"ready\",\"address\":\"http://127.0.0.1:1\",\"extra\":1}\n",
            ReadinessError::Malformed,
        ),
        ("not json\n", ReadinessError::Malformed),
        (
            "{\"protocol_version\":1,\"state\":\"starting\",\"address\":\"http://127.0.0.1:1\"}\n",
            ReadinessError::InvalidField("state"),
        ),
        (
            "{\"protocol_version\":1,\"state\":\"ready\",\"address\":\"\"}\n",
            ReadinessError::InvalidField("address"),
        ),
        ("\n", ReadinessError::Malformed),
    ];
    for (text, expected) in cases {
        assert_eq!(
            read_readiness_report(Cursor::new(text.as_bytes())),
            Err(expected),
            "{text}"
        );
    }
    assert_eq!(
        read_readiness_report(Cursor::new(b"")),
        Err(ReadinessError::Malformed)
    );
}

#[test]
fn readiness_enforces_size_limit() {
    let text = format!("{}\n", "x".repeat(MAX_READINESS_REPORT_BYTES));
    assert_eq!(
        read_readiness_report(Cursor::new(text.as_bytes())),
        Err(ReadinessError::TooLarge)
    );
    let long_without_newline = "x".repeat(MAX_READINESS_REPORT_BYTES + 1);
    assert_eq!(
        read_readiness_report(Cursor::new(long_without_newline.as_bytes())),
        Err(ReadinessError::TooLarge)
    );
}

#[test]
fn readiness_writer_rejects_invalid_state() {
    let report = ReadinessReport {
        protocol_version: 1,
        state: "starting".to_string(),
        address: "http://127.0.0.1:1".to_string(),
    };
    let mut bytes = Vec::new();
    assert_eq!(
        write_readiness_report(&mut bytes, &report),
        Err(ReadinessError::InvalidField("state"))
    );
    assert!(bytes.is_empty());
}

#[test]
fn b164_readiness_writer_rejects_an_invalid_address() {
    let report = ReadinessReport {
        protocol_version: 1,
        state: READY_STATE.to_string(),
        address: String::new(),
    };
    let mut bytes = Vec::new();
    assert_eq!(
        write_readiness_report(&mut bytes, &report),
        Err(ReadinessError::InvalidField("address"))
    );
    assert!(bytes.is_empty());
}

#[test]
fn readiness_reports_read_failure() {
    struct FailingReader;
    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("read failed"))
        }
    }
    let result = read_readiness_report(io::BufReader::new(FailingReader));
    assert_eq!(result, Err(ReadinessError::ReadFailed));
}
