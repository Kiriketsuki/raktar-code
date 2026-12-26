//! Typed thread history page read call of spec 02 B36.

use raktar_wire::{HISTORY_PAGE, HistoryPageReply, SessionToken};
use reqwest::Url;
use serde_json::Value;

use crate::connection::ConnectionClient;
use crate::error::ClientError;
use crate::http::HttpClient;

const VERSION_SEGMENT: &str = "v1";
const THREADS_SEGMENT: &str = "threads";
const HISTORY_SEGMENT: &str = "history";
const CURSOR_QUERY_KEY: &str = "cursor";
const EMPTY_THREAD_ID_MESSAGE: &str = "the thread id is required";
const BAD_BASE_URL_MESSAGE: &str = "the base URL is not valid";
const BAD_REPLY_MESSAGE: &str = "the history page reply is not valid";

impl HttpClient {
    pub async fn read_history_page(
        &self,
        session_token: &SessionToken,
        thread_id: &str,
        cursor: Option<&str>,
    ) -> Result<HistoryPageReply, ClientError> {
        let reply = self
            .get_history_page_raw(session_token, thread_id, cursor)
            .await?;
        parse_history_page(reply)
    }

    pub(crate) async fn get_history_page_raw(
        &self,
        session_token: &SessionToken,
        thread_id: &str,
        cursor: Option<&str>,
    ) -> Result<Value, ClientError> {
        let url = history_page_url(self.base_url(), thread_id, cursor)?;
        self.get_json(url, HISTORY_PAGE, Some(session_token)).await
    }
}

impl ConnectionClient {
    pub async fn read_history_page(
        &self,
        thread_id: &str,
        cursor: Option<&str>,
    ) -> Result<HistoryPageReply, ClientError> {
        self.read_history_page_with_identity(None, thread_id, cursor)
            .await
    }

    pub(crate) async fn read_history_page_with_identity(
        &self,
        expected_identity: Option<String>,
        thread_id: &str,
        cursor: Option<&str>,
    ) -> Result<HistoryPageReply, ClientError> {
        if thread_id.trim().is_empty() {
            return Err(ClientError::input(EMPTY_THREAD_ID_MESSAGE));
        }
        let reply = self
            .read_history_route_with_identity(
                expected_identity,
                thread_id.to_string(),
                cursor.map(str::to_string),
            )
            .await?;
        parse_history_page(reply)
    }
}

pub(crate) fn history_page_url(
    base: &Url,
    thread_id: &str,
    cursor: Option<&str>,
) -> Result<Url, ClientError> {
    if thread_id.trim().is_empty() {
        return Err(ClientError::input(EMPTY_THREAD_ID_MESSAGE));
    }
    let mut url = base.clone();
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|_| ClientError::input(BAD_BASE_URL_MESSAGE))?;
        segments.clear();
        segments.push(VERSION_SEGMENT);
        segments.push(THREADS_SEGMENT);
        segments.push(thread_id);
        segments.push(HISTORY_SEGMENT);
    }
    url.set_query(None);
    if let Some(cursor) = cursor {
        url.query_pairs_mut().append_pair(CURSOR_QUERY_KEY, cursor);
    }
    Ok(url)
}

fn parse_history_page(reply: Value) -> Result<HistoryPageReply, ClientError> {
    serde_json::from_value(reply).map_err(|_| ClientError::protocol(BAD_REPLY_MESSAGE))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const BASE_URL: &str = "http://127.0.0.1:4123";

    fn base() -> Url {
        Url::parse(BASE_URL).expect("base URL")
    }

    #[test]
    fn url_builds_without_cursor() {
        let url = history_page_url(&base(), "thread-1", None).expect("history URL");
        assert_eq!(
            url.as_str(),
            "http://127.0.0.1:4123/v1/threads/thread-1/history"
        );
    }

    #[test]
    fn url_builds_with_cursor_and_allows_empty_cursor() {
        let with_cursor =
            history_page_url(&base(), "thread-1", Some("42")).expect("history URL with cursor");
        assert_eq!(
            with_cursor.as_str(),
            "http://127.0.0.1:4123/v1/threads/thread-1/history?cursor=42"
        );
        let empty_cursor =
            history_page_url(&base(), "thread-1", Some("")).expect("history URL with empty cursor");
        assert_eq!(
            empty_cursor.as_str(),
            "http://127.0.0.1:4123/v1/threads/thread-1/history?cursor="
        );
    }

    #[test]
    fn url_encodes_special_characters_in_thread_id() {
        let url = history_page_url(&base(), "thread/a ?#b", Some("7")).expect("encoded URL");
        assert_eq!(url.path(), "/v1/threads/thread%2Fa%20%3F%23b/history");
        assert_eq!(url.query(), Some("cursor=7"));
    }

    #[test]
    fn url_rejects_empty_or_whitespace_thread_id() {
        let empty = history_page_url(&base(), "", Some("1")).expect_err("empty thread id");
        assert_eq!(empty.tag(), "input");
        assert_eq!(empty.message(), EMPTY_THREAD_ID_MESSAGE);

        let spaces = history_page_url(&base(), "   ", None).expect_err("whitespace thread id");
        assert_eq!(spaces.tag(), "input");
        assert_eq!(spaces.message(), EMPTY_THREAD_ID_MESSAGE);
    }

    #[test]
    fn parse_history_page_accepts_null_and_present_next_cursor() {
        let end = json!({
            "items": [{"ordinal": 1}],
            "next_cursor": null,
            "has_older_items": false
        });
        let page = parse_history_page(end).expect("valid final page");
        assert_eq!(page.items, vec![json!({"ordinal": 1})]);
        assert_eq!(page.next_cursor, None);
        assert!(!page.has_older_items);

        let more = json!({
            "items": [{"ordinal": 2}],
            "next_cursor": "2",
            "has_older_items": true
        });
        let page = parse_history_page(more).expect("valid continuing page");
        assert_eq!(page.items, vec![json!({"ordinal": 2})]);
        assert_eq!(page.next_cursor.as_deref(), Some("2"));
        assert!(page.has_older_items);
    }

    #[test]
    fn parse_history_page_rejects_invalid_reply() {
        let missing_cursor = parse_history_page(json!({
            "items": [],
            "has_older_items": false
        }))
        .expect_err("missing next_cursor must fail");
        assert_eq!(missing_cursor.tag(), "protocol");
        assert_eq!(missing_cursor.message(), BAD_REPLY_MESSAGE);

        let bad_items = parse_history_page(json!({
            "items": "not-an-array",
            "next_cursor": null,
            "has_older_items": false
        }))
        .expect_err("non-array items must fail");
        assert_eq!(bad_items.tag(), "protocol");
        assert_eq!(bad_items.message(), BAD_REPLY_MESSAGE);
    }
}
