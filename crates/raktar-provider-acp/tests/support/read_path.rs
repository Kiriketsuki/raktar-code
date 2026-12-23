use super::transport::{PipeEnd, extract_id, extract_method, write_line};

pub fn initialize_reply(id: &str, result: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":"{id}","result":{result}}}"#)
}

pub fn version_one_reply_of_length(id: &str, length: usize) -> String {
    let prefix = format!(
        r#"{{"jsonrpc":"2.0","id":"{id}","result":{{"protocolVersion":1,"agentCapabilities":{{}},"agentInfo":{{"name":""#
    );
    let suffix = r#"","version":"1.0.0"}}}"#;
    let fixed = prefix.len() + suffix.len();
    assert!(length >= fixed, "line length is shorter than the envelope");
    let mut line = String::with_capacity(length);
    line.push_str(&prefix);
    line.extend(std::iter::repeat_n('a', length - fixed));
    line.push_str(suffix);
    assert_eq!(line.len(), length);
    line
}

pub async fn raw_initialize_peer<F>(
    mut peer: PipeEnd,
    build_initialize_reply: F,
    session_id: Option<String>,
) where
    F: FnOnce(&str) -> String,
{
    let mut builder = Some(build_initialize_reply);
    while let Some(line) = peer.reader.next_line().await {
        let (Some(method), Some(id)) = (extract_method(&line), extract_id(&line)) else {
            continue;
        };
        match method {
            "initialize" => {
                let Some(build) = builder.take() else {
                    continue;
                };
                let reply = build(id);
                write_line(&mut peer.writer, &reply)
                    .await
                    .expect("write initialize reply");
            }
            "session/new" => {
                let Some(session_id) = session_id.as_deref() else {
                    continue;
                };
                let reply = format!(
                    r#"{{"jsonrpc":"2.0","id":"{id}","result":{{"sessionId":"{session_id}"}}}}"#
                );
                write_line(&mut peer.writer, &reply)
                    .await
                    .expect("write session reply");
            }
            _ => {}
        }
    }
}

/// Failure that the peer injects in place of a session call reply.
pub enum SessionCallFailure {
    Line(String),
    Close,
}

/// Peer that answers initialize and then fails the named session call.
pub async fn raw_failing_session_call_peer(
    mut peer: PipeEnd,
    load_session: bool,
    failure: SessionCallFailure,
) {
    let capabilities = if load_session {
        r#"{"loadSession":true}"#
    } else {
        "{}"
    };
    let initialize = format!(
        r#"{{"jsonrpc":"2.0","id":"__ID__","result":{{"protocolVersion":1,"agentCapabilities":{capabilities},"agentInfo":{{"name":"raw-agent","version":"1.0.0"}}}}}}"#
    );
    let session_method = if load_session {
        "session/load"
    } else {
        "session/new"
    };
    while let Some(line) = peer.reader.next_line().await {
        let (Some(method), Some(id)) = (extract_method(&line), extract_id(&line)) else {
            continue;
        };
        if method == "initialize" {
            let reply = initialize.replace("__ID__", id);
            write_line(&mut peer.writer, &reply)
                .await
                .expect("write initialize reply");
            continue;
        }
        if method != session_method {
            continue;
        }
        match &failure {
            SessionCallFailure::Line(line) => {
                write_line(&mut peer.writer, line)
                    .await
                    .expect("write session failure line");
            }
            SessionCallFailure::Close => peer.writer.close(),
        }
        while peer.reader.next_line().await.is_some() {}
        return;
    }
}

pub async fn raw_oversize_update_peer(mut peer: PipeEnd, update_line: String) {
    const INITIALIZE: &str = r#"{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"raw-agent","version":"1.0.0"}}"#;
    while let Some(line) = peer.reader.next_line().await {
        let (Some(method), Some(id)) = (extract_method(&line), extract_id(&line)) else {
            continue;
        };
        let reply = match method {
            "initialize" => initialize_reply(id, INITIALIZE),
            "session/new" => format!(
                r#"{{"jsonrpc":"2.0","id":"{id}","result":{{"sessionId":"native-bound"}}}}"#
            ),
            "session/prompt" => update_line.clone(),
            _ => continue,
        };
        write_line(&mut peer.writer, &reply)
            .await
            .expect("write peer reply");
    }
}
