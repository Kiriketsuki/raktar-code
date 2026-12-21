use std::io::{self, Cursor, Read};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use raktar_launch::{
    LaunchError, LaunchInput, LaunchMessage, MAX_LAUNCH_MESSAGE_BYTES, MIN_STARTUP_SECRET_LENGTH,
    read_launch_message, validate_startup_secret, write_launch_message,
};

const SECRET: &str = "launch-test-secret-0123456789abcdef";
const TOKEN: &str = "2fcb892719894cb7d30cc29c27b8a8e164f76cc9dca377d275b468ae63f5a158";

fn valid_line() -> String {
    format!(
        "{{\"home_path\":\"C:/state\",\"bind_host\":\"127.0.0.1\",\"port\":48211,\"startup_secret\":\"{SECRET}\",\"startup_token\":\"{TOKEN}\"}}\n"
    )
}

fn valid_message() -> LaunchMessage {
    LaunchMessage {
        home_path: PathBuf::from("C:/state"),
        bind_host: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 48211,
        startup_secret: SECRET.to_string(),
        startup_token: TOKEN.to_string(),
    }
}

fn parse(text: &str) -> Result<LaunchInput, LaunchError> {
    read_launch_message(Cursor::new(text.as_bytes()))
}

#[test]
fn launch_round_trip_writes_and_reads_message() {
    let message = valid_message();
    let mut bytes = Vec::new();
    write_launch_message(&mut bytes, &message).expect("write launch message");
    let text = String::from_utf8(bytes).expect("launch line is utf8");
    assert!(text.ends_with('\n'));
    assert_eq!(parse(&text), Ok(LaunchInput::Message(message)));
}

#[test]
fn launch_parses_valid_message_and_redacts_debug() {
    let input = parse(&valid_line()).expect("parse");
    let LaunchInput::Message(message) = input else {
        panic!("expected message");
    };
    assert_eq!(message.home_path, PathBuf::from("C:/state"));
    assert_eq!(message.port, 48211);
    assert_eq!(message.startup_secret, SECRET);
    assert_eq!(message.startup_token, TOKEN);
    let debug = format!("{message:?}");
    assert!(!debug.contains(SECRET));
    assert!(!debug.contains(TOKEN));
}

#[test]
fn launch_missing_and_empty_stream_are_distinct() {
    assert_eq!(parse("").expect("missing"), LaunchInput::Missing);
    assert_eq!(parse("\n"), Err(LaunchError::Malformed));
}

#[test]
fn launch_rejects_each_invalid_field() {
    let cases = [
        (
            valid_line().replace("C:/state", ""),
            LaunchError::InvalidField("home_path"),
        ),
        (
            valid_line().replace("127.0.0.1", "bad host"),
            LaunchError::InvalidField("bind_host"),
        ),
        (
            valid_line().replace("48211", "0"),
            LaunchError::InvalidField("port"),
        ),
        (
            valid_line().replace("\"port\":48211", "\"port\":\"not-a-number\""),
            LaunchError::Malformed,
        ),
        (
            valid_line().replace(SECRET, ""),
            LaunchError::StartupSecretTooShort,
        ),
        (
            valid_line().replace(SECRET, &"s".repeat(MIN_STARTUP_SECRET_LENGTH - 1)),
            LaunchError::StartupSecretTooShort,
        ),
        (
            valid_line().replace(TOKEN, "short"),
            LaunchError::InvalidField("startup_token"),
        ),
        (
            valid_line().replace("\"port\":48211,", ""),
            LaunchError::Malformed,
        ),
        (
            valid_line().replace("}", ",\"extra\":1}"),
            LaunchError::Malformed,
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(parse(&text), Err(expected), "{text}");
    }
}

#[test]
fn launch_writer_rejects_invalid_message() {
    let mut bytes = Vec::new();
    let mut short_secret = valid_message();
    short_secret.startup_secret = "s".repeat(MIN_STARTUP_SECRET_LENGTH - 1);
    assert_eq!(
        write_launch_message(&mut bytes, &short_secret),
        Err(LaunchError::StartupSecretTooShort)
    );
    assert!(bytes.is_empty());

    let mut network_host = valid_message();
    network_host.bind_host = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
    assert_eq!(
        write_launch_message(&mut bytes, &network_host),
        Err(LaunchError::NonLoopbackBindHost)
    );
    assert!(bytes.is_empty());
}

#[test]
fn a20_launch_accepts_only_loopback_bind_hosts() {
    let cases = [
        ("127.0.0.1", "127.0.0.1"),
        ("127.0.0.2", "127.0.0.2"),
        ("::1", "::1"),
        ("localhost", "127.0.0.1"),
    ];
    for (host, expected) in cases {
        let text = valid_line().replace("127.0.0.1", host);
        let input = parse(&text).expect("loopback host");
        let LaunchInput::Message(message) = input else {
            panic!("expected message");
        };
        assert_eq!(message.bind_host.to_string(), expected);
    }
    for host in ["0.0.0.0", "192.168.1.10", "::"] {
        let text = valid_line().replace("127.0.0.1", host);
        assert_eq!(
            parse(&text),
            Err(LaunchError::NonLoopbackBindHost),
            "{host}"
        );
    }
}

#[test]
fn launch_accepts_secret_at_named_minimum_length() {
    let secret = "s".repeat(MIN_STARTUP_SECRET_LENGTH);
    let text = valid_line().replace(SECRET, &secret);
    let input = parse(&text).expect("minimum secret");
    let LaunchInput::Message(message) = input else {
        panic!("expected message");
    };
    assert_eq!(message.startup_secret, secret);
}

#[test]
fn startup_secret_rules_enforce_named_minimum() {
    let exact = "s".repeat(MIN_STARTUP_SECRET_LENGTH);
    assert_eq!(validate_startup_secret(&exact), Ok(()));
    let short = "s".repeat(MIN_STARTUP_SECRET_LENGTH - 1);
    assert_eq!(
        validate_startup_secret(&short),
        Err(LaunchError::StartupSecretTooShort)
    );
    let with_control = format!("{exact}\n");
    assert_eq!(
        validate_startup_secret(&with_control),
        Err(LaunchError::InvalidField("startup_secret"))
    );
}

#[test]
fn launch_enforces_size_limit() {
    let text = format!("{}\n", "x".repeat(MAX_LAUNCH_MESSAGE_BYTES));
    assert_eq!(parse(&text), Err(LaunchError::TooLarge));
    let long_without_newline = "x".repeat(MAX_LAUNCH_MESSAGE_BYTES + 1);
    assert_eq!(parse(&long_without_newline), Err(LaunchError::TooLarge));
}

#[test]
fn launch_reports_read_failure() {
    struct FailingReader;
    impl Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("read failed"))
        }
    }
    let result = read_launch_message(io::BufReader::new(FailingReader));
    assert_eq!(result, Err(LaunchError::ReadFailed));
}
