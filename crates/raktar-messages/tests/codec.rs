use raktar_messages::{
    ErrorKind, FORMAT_VERSION, FromValue, MAX_DEPTH, ToValue, Value, read, read_bytes,
    record_field, variant_payload, write,
};

fn sample_values() -> Vec<Value> {
    vec![
        Value::Bool(false),
        Value::Bool(true),
        Value::I64(0),
        Value::I64(-1),
        Value::I64(i64::MAX),
        Value::I64(i64::MIN),
        Value::U64(0),
        Value::U64(u64::MAX),
        Value::Text(String::new()),
        Value::Text("quote \" and slash \\".to_string()),
        Value::Text("tab\tline\ncarriage\r".to_string()),
        Value::Text("\u{0}\u{1}\u{1f}\u{7f}".to_string()),
        Value::Text("h\u{e9}llo \u{4e16}\u{754c}\u{2028}\u{2029}".to_string()),
        Value::List(Vec::new()),
        Value::List(vec![
            Value::List(vec![Value::U64(1), Value::I64(-2)]),
            Value::Bool(true),
        ]),
        Value::Record(Vec::new()),
        Value::Record(vec![
            ("id".to_string(), Value::U64(42)),
            ("name".to_string(), Value::Text("snow".to_string())),
        ]),
        Value::Variant {
            tag: "Ready".to_string(),
            value: Box::new(Value::Record(vec![("ok".to_string(), Value::Bool(true))])),
        },
    ]
}

#[test]
fn round_trip_covers_each_value_form_and_version() {
    assert_eq!(FORMAT_VERSION, 1);
    for value in sample_values() {
        for version in [0u64, 7, u64::MAX] {
            let text = write(&value, version).expect("write");
            let decoded = read(&text).expect("read");
            assert_eq!(decoded.value_version, version);
            assert_eq!(decoded.value, value);
        }
    }
}

#[test]
fn deep_nesting_round_trips_at_the_limit() {
    let mut nested = Value::U64(1);
    for _ in 0..MAX_DEPTH {
        nested = Value::List(vec![nested]);
    }
    let text = write(&nested, 5).expect("write at limit");
    assert_eq!(read(&text).expect("read at limit").value, nested);
    let too_deep = Value::List(vec![nested]);
    let error = write(&too_deep, 5).expect_err("write past limit");
    assert_eq!(error.kind, ErrorKind::NestingTooDeep);
    let text = format!(
        "rkm1 7 {}u1{}",
        "[".repeat(MAX_DEPTH + 1),
        "]".repeat(MAX_DEPTH + 1)
    );
    let error = read(&text).expect_err("read past limit");
    assert_eq!(error.kind, ErrorKind::NestingTooDeep);
}

#[test]
fn writer_is_deterministic_and_matches_the_grammar() {
    let value = Value::Record(vec![
        ("id".to_string(), Value::U64(1)),
        ("name".to_string(), Value::Text("a\"b".to_string())),
        (
            "tags".to_string(),
            Value::List(vec![Value::Text("x".to_string())]),
        ),
        (
            "state".to_string(),
            Value::Variant {
                tag: "Ready".to_string(),
                value: Box::new(Value::Bool(true)),
            },
        ),
    ]);
    let first = write(&value, 3).expect("write");
    assert_eq!(first, write(&value.clone(), 3).expect("write clone"));
    assert_eq!(
        first,
        "rkm1 3 {\"id\":u1,\"name\":\"a\\\"b\",\"tags\":[\"x\"],\"state\":(\"Ready\":true)}"
    );
    let duplicate = Value::Record(vec![
        ("a".to_string(), Value::U64(1)),
        ("a".to_string(), Value::U64(2)),
    ]);
    let error = write(&duplicate, 1).expect_err("duplicate field");
    assert_eq!(error.kind, ErrorKind::DuplicateField);
}

#[test]
fn writer_output_holds_no_raw_line_break() {
    let value = Value::Record(vec![
        (
            "line\nbreak".to_string(),
            Value::Text("a\nb\rc\u{2028}d\u{2029}e".to_string()),
        ),
        (
            "tag".to_string(),
            Value::Variant {
                tag: "x\ny\rz\u{2028}w\u{2029}".to_string(),
                value: Box::new(Value::Text("end\r\n".to_string())),
            },
        ),
    ]);
    let text = write(&value, 1).expect("write");
    for forbidden in ['\n', '\r', '\u{2028}', '\u{2029}'] {
        assert!(!text.contains(forbidden), "raw line break {forbidden:?}");
    }
}

#[test]
fn reader_reports_each_error_kind() {
    let cases: &[(&str, ErrorKind, usize)] = &[
        ("", ErrorKind::EmptyInput, 0),
        ("xkm1 7 u1", ErrorKind::BadHeader, 0),
        ("rkm", ErrorKind::BadHeader, 3),
        ("rkm1 7", ErrorKind::BadHeader, 6),
        ("rkm1 x u1", ErrorKind::BadHeader, 5),
        ("rkm2 7 u1", ErrorKind::UnknownFormatVersion, 3),
        ("rkm1 7 ", ErrorKind::UnexpectedEnd, 7),
        ("rkm1 7 \"abc", ErrorKind::UnexpectedEnd, 11),
        ("rkm1 7 [u1", ErrorKind::UnexpectedEnd, 10),
        ("rkm1 7 x", ErrorKind::UnexpectedCharacter, 7),
        ("rkm1 7 [u1,]", ErrorKind::UnexpectedCharacter, 11),
        ("rkm1 7 \"a\nb\"", ErrorKind::UnexpectedCharacter, 9),
        ("rkm1 7 \"a\tb\"", ErrorKind::UnexpectedCharacter, 9),
        ("rkm1 7 \"\\x\"", ErrorKind::BadEscape, 8),
        ("rkm1 7 \"\\u{}\"", ErrorKind::BadEscape, 8),
        ("rkm1 7 \"\\u{zz}\"", ErrorKind::BadEscape, 8),
        ("rkm1 7 \"\\u{d800}\"", ErrorKind::BadEscape, 8),
        ("rkm1 7 \"\\u{110000}\"", ErrorKind::BadEscape, 8),
        ("rkm1 7 \"\\u{1234567}\"", ErrorKind::BadEscape, 8),
        (
            "rkm1 7 u18446744073709551616",
            ErrorKind::IntegerOverflow,
            8,
        ),
        ("rkm1 7 i9223372036854775808", ErrorKind::IntegerOverflow, 7),
        (
            "rkm1 7 i-9223372036854775809",
            ErrorKind::IntegerOverflow,
            7,
        ),
        (
            "rkm1 18446744073709551616 u1",
            ErrorKind::IntegerOverflow,
            5,
        ),
        ("rkm1 7 u1x", ErrorKind::TrailingInput, 9),
        ("rkm1 7 u1 ", ErrorKind::TrailingInput, 9),
        ("rkm1 7 {\"a\":u1,\"a\":u2}", ErrorKind::DuplicateField, 15),
    ];
    for (text, kind, offset) in cases {
        let error = read(text).expect_err("must fail");
        assert_eq!(error.kind, *kind, "text: {text:?}");
        assert_eq!(error.offset, *offset, "offset for {text:?}");
    }
    let bad_escape = read("rkm1 7 \"a\\x\"").expect_err("bad escape");
    assert_eq!(bad_escape.kind, ErrorKind::BadEscape);
    assert_eq!(bad_escape.offset, 9);
    let trailing = read("rkm1 7 u1x").expect_err("trailing");
    assert_eq!(trailing.kind, ErrorKind::TrailingInput);
    assert_eq!(trailing.offset, 9);
    let unknown = read("rkm2 7 u1").expect_err("unknown format");
    assert_eq!(unknown.kind, ErrorKind::UnknownFormatVersion);
    assert_eq!(unknown.offset, 3);
    let invalid = read_bytes(b"rkm1 7 \"\xff\"").expect_err("invalid utf8");
    assert_eq!(invalid.kind, ErrorKind::InvalidUtf8);
    assert_eq!(invalid.offset, 8);
}

#[test]
fn reader_survives_every_prefix_and_single_byte_change() {
    let value = Value::Record(vec![
        ("flag".to_string(), Value::Bool(true)),
        ("signed".to_string(), Value::I64(i64::MIN)),
        ("count".to_string(), Value::U64(u64::MAX)),
        (
            "text".to_string(),
            Value::Text("a\"b\\c\nd\u{0}\u{e9}\u{4e16}".to_string()),
        ),
        (
            "list".to_string(),
            Value::List(vec![Value::I64(-7), Value::U64(8)]),
        ),
        (
            "state".to_string(),
            Value::Variant {
                tag: "Ok".to_string(),
                value: Box::new(Value::Record(Vec::new())),
            },
        ),
    ]);
    let text = write(&value, 9).expect("write");
    assert_eq!(read(&text).expect("read").value, value);
    let bytes = text.as_bytes();
    for end in 0..=bytes.len() {
        let prefix = bytes.get(..end).expect("prefix range");
        if let Err(error) = read_bytes(prefix) {
            assert!(error.offset <= end, "prefix length {end}");
        }
    }
    for index in 0..bytes.len() {
        for replacement in 0u8..=255 {
            let mut changed = bytes.to_vec();
            changed[index] = replacement;
            if let Err(error) = read_bytes(&changed) {
                assert!(
                    error.offset <= changed.len(),
                    "change {index}:{replacement}"
                );
            }
        }
    }
}

#[test]
fn helpers_read_fields_and_variants() {
    let record = Value::Record(vec![
        ("id".to_string(), Value::U64(5)),
        ("name".to_string(), Value::Text("a".to_string())),
    ]);
    assert_eq!(record_field(&record, "id").unwrap(), &Value::U64(5));
    let missing = record_field(&record, "missing").unwrap_err();
    assert_eq!(missing.kind, ErrorKind::MissingField);
    let wrong = record_field(&Value::Bool(true), "id").unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::WrongKind);
    let variant = Value::Variant {
        tag: "Ready".to_string(),
        value: Box::new(Value::I64(-1)),
    };
    assert_eq!(variant_payload(&variant, "Ready").unwrap(), &Value::I64(-1));
    let unknown = variant_payload(&variant, "Other").unwrap_err();
    assert_eq!(unknown.kind, ErrorKind::UnknownTag);
    let list = Value::List(Vec::new());
    let wrong = variant_payload(&list, "Ready").unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::WrongKind);
}

#[test]
fn traits_map_types_to_and_from_values() {
    assert_eq!(true.to_value(), Value::Bool(true));
    assert_eq!(i64::MIN.to_value(), Value::I64(i64::MIN));
    assert_eq!(u64::MAX.to_value(), Value::U64(u64::MAX));
    let owned = String::from("owned");
    assert_eq!(owned.to_value(), Value::Text(owned.clone()));
    assert!(bool::from_value(Value::Bool(true)).unwrap());
    assert_eq!(i64::from_value(Value::I64(-2)).unwrap(), -2);
    assert_eq!(u64::from_value(Value::U64(3)).unwrap(), 3);
    assert_eq!(String::from_value(Value::Text(owned)).unwrap(), "owned");
    let wrong = bool::from_value(Value::U64(1)).unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::WrongKind);
    let wrong = i64::from_value(Value::Bool(true)).unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::WrongKind);
    let text = Value::Text("1".to_string());
    let wrong = u64::from_value(text).unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::WrongKind);
    let wrong = String::from_value(Value::Bool(false)).unwrap_err();
    assert_eq!(wrong.kind, ErrorKind::WrongKind);
}
