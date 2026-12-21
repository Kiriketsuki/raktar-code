//! Secret token values with redacted Debug output.

use std::fmt;

use serde::{Deserialize, Serialize};

const REDACTED: &str = "[redacted]";

macro_rules! secret_string {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn expose(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(formatter, "{}[{REDACTED}]", stringify!($name))
            }
        }
    };
}

secret_string!(
    /// Area 01 startup token carried by a session start request.
    StartupToken
);
secret_string!(
    /// Bearer session credential returned by session start.
    SessionToken
);
secret_string!(
    /// Short lived connection pass returned by a pass request.
    ConnectionPass
);
