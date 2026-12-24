use crate::messages::{push_text, required};
use crate::value::{FromValue, ToValue, Value, ValueError};

/// Native conversation id that one thread keeps in the server store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadConversationRecord {
    pub thread_id: String,
    pub native_conversation_id: String,
}

impl ToValue for ThreadConversationRecord {
    fn to_value(&self) -> Value {
        let mut fields = Vec::new();
        push_text(&mut fields, "thread_id", &self.thread_id);
        push_text(
            &mut fields,
            "native_conversation_id",
            &self.native_conversation_id,
        );
        Value::Record(fields)
    }
}

impl FromValue for ThreadConversationRecord {
    fn from_value(value: Value) -> Result<Self, ValueError> {
        Ok(Self {
            thread_id: required(&value, "thread_id")?,
            native_conversation_id: required(&value, "native_conversation_id")?,
        })
    }
}
