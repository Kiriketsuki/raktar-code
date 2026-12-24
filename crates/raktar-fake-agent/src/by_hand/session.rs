//! Session file store for the by-hand agent.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

const SESSION_ID_PREFIX: &str = "by-hand-";
const SESSION_FILE_SUFFIX: &str = ".json";
const USER_ROLE: &str = "user";
const AGENT_ROLE: &str = "agent";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageRole {
    User,
    Agent,
}

impl MessageRole {
    fn as_str(self) -> &'static str {
        match self {
            Self::User => USER_ROLE,
            Self::Agent => AGENT_ROLE,
        }
    }

    fn parse(value: &str) -> io::Result<Self> {
        match value {
            USER_ROLE => Ok(Self::User),
            AGENT_ROLE => Ok(Self::Agent),
            other => Err(invalid_data(format!("unknown role: {other}"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    pub role: MessageRole,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionState {
    pub session_id: String,
    pub cwd: String,
    pub messages: Vec<StoredMessage>,
}

impl SessionState {
    pub fn push_user(&mut self, text: &str) {
        self.messages.push(StoredMessage {
            role: MessageRole::User,
            text: text.to_owned(),
        });
    }

    pub fn push_agent(&mut self, text: &str) {
        self.messages.push(StoredMessage {
            role: MessageRole::Agent,
            text: text.to_owned(),
        });
    }

    pub fn first_user_message(&self) -> Option<&str> {
        self.messages
            .iter()
            .find(|message| message.role == MessageRole::User)
            .map(|message| message.text.as_str())
    }
}

pub fn create(folder: &str, cwd: &Path) -> io::Result<String> {
    fs::create_dir_all(folder)?;
    let session_id = next_session_id(folder)?;
    let state = SessionState {
        session_id: session_id.clone(),
        cwd: cwd.to_string_lossy().into_owned(),
        messages: Vec::new(),
    };
    save(folder, &state)?;
    Ok(session_id)
}

pub fn load(folder: &str, session_id: &str) -> io::Result<SessionState> {
    let path = session_path(folder, session_id)?;
    let text = fs::read_to_string(path)?;
    let state = parse_state(&text)?;
    if state.session_id != session_id {
        return Err(invalid_data("session id mismatch"));
    }
    Ok(state)
}

pub fn save(folder: &str, state: &SessionState) -> io::Result<()> {
    let path = session_path(folder, &state.session_id)?;
    let value = state_to_json(state);
    let text =
        serde_json::to_string_pretty(&value).map_err(|error| invalid_data(error.to_string()))?;
    fs::write(path, text)
}

fn next_session_id(folder: &str) -> io::Result<String> {
    let mut highest = 0usize;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if let Some(number) = session_number(name) {
            highest = highest.max(number);
        }
    }
    let next = highest
        .checked_add(1)
        .ok_or_else(|| io::Error::other("session id overflow"))?;
    Ok(format!("{SESSION_ID_PREFIX}{next}"))
}

fn session_number(file_name: &str) -> Option<usize> {
    let stem = file_name.strip_suffix(SESSION_FILE_SUFFIX)?;
    let number = stem.strip_prefix(SESSION_ID_PREFIX)?;
    number.parse().ok()
}

fn session_path(folder: &str, session_id: &str) -> io::Result<PathBuf> {
    if !valid_session_id(session_id) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid session id",
        ));
    }
    Ok(Path::new(folder).join(format!("{session_id}{SESSION_FILE_SUFFIX}")))
}

fn valid_session_id(session_id: &str) -> bool {
    let Some(number) = session_id.strip_prefix(SESSION_ID_PREFIX) else {
        return false;
    };
    !number.is_empty() && number.chars().all(|character| character.is_ascii_digit())
}

fn parse_state(text: &str) -> io::Result<SessionState> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| invalid_data(error.to_string()))?;
    let object = value
        .as_object()
        .ok_or_else(|| invalid_data("session is not an object"))?;
    let session_id = string_field(object, "sessionId")?;
    let cwd = string_field(object, "cwd")?;
    let messages_value = object
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_data("messages is not a list"))?;
    let messages = messages_value
        .iter()
        .map(parse_message)
        .collect::<io::Result<Vec<_>>>()?;
    Ok(SessionState {
        session_id,
        cwd,
        messages,
    })
}

fn string_field(object: &Map<String, Value>, name: &str) -> io::Result<String> {
    object
        .get(name)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| invalid_data(format!("missing {name}")))
}

fn parse_message(value: &Value) -> io::Result<StoredMessage> {
    let object = value
        .as_object()
        .ok_or_else(|| invalid_data("message is not an object"))?;
    let role = MessageRole::parse(&string_field(object, "role")?)?;
    let text = string_field(object, "text")?;
    Ok(StoredMessage { role, text })
}

fn state_to_json(state: &SessionState) -> Value {
    let messages = state
        .messages
        .iter()
        .map(|message| {
            json!({
                "role": message.role.as_str(),
                "text": message.text.clone(),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "sessionId": state.session_id.clone(),
        "cwd": state.cwd.clone(),
        "messages": messages,
    })
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
