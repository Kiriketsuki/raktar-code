//! Length limit for ids that a client sends. Spec 02 B189 and B190.

/// Error message for an id over the limit. Spec 02 B190.
pub(super) const ID_TOO_LONG_MESSAGE: &str = "the id is over the length limit";

pub(super) use raktar_core::id_within_limit;
