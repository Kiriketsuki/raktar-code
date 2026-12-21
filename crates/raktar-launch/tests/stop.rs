use std::io::Cursor;

use raktar_launch::{
    MAX_STOP_REQUEST_BYTES, StopError, StopInput, read_stop_request, write_stop_request,
};

#[test]
fn stop_request_round_trips() {
    let mut bytes = Vec::new();
    write_stop_request(&mut bytes).expect("write stop request");
    assert!(bytes.ends_with(b"\n"));
    assert!(bytes.len() <= MAX_STOP_REQUEST_BYTES);
    let input = read_stop_request(Cursor::new(bytes)).expect("read stop request");
    assert_eq!(input, StopInput::Stop);
}

#[test]
fn end_of_file_is_not_a_stop() {
    let input = read_stop_request(Cursor::new(Vec::new())).expect("empty stream");
    assert_eq!(input, StopInput::EndOfFile);
}

#[test]
fn malformed_stop_line_is_rejected() {
    assert_eq!(
        read_stop_request(Cursor::new(b"not json\n".to_vec())),
        Err(StopError::Malformed)
    );
    assert_eq!(
        read_stop_request(Cursor::new(b"{\"request\":\"other\"}\n".to_vec())),
        Err(StopError::InvalidField("request"))
    );
    assert_eq!(
        read_stop_request(Cursor::new(
            b"{\"request\":\"stop\",\"extra\":1}\n".to_vec()
        )),
        Err(StopError::Malformed)
    );
}

#[test]
fn oversize_stop_line_is_rejected() {
    let mut line = vec![b'x'; MAX_STOP_REQUEST_BYTES + 1];
    line.push(b'\n');
    assert_eq!(
        read_stop_request(Cursor::new(line)),
        Err(StopError::TooLarge)
    );
}

#[test]
fn stop_line_accepts_carriage_return() {
    let input =
        read_stop_request(Cursor::new(b"{\"request\":\"stop\"}\r\n".to_vec())).expect("crlf");
    assert_eq!(input, StopInput::Stop);
}
