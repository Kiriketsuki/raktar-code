//! Length limit for ids that a client sends. Spec 02 B189 and B190.

use raktar_core::{trim_white_space, utf16_length};

/// Maximum length of a client supplied id in UTF-16 code units after the trim.
/// Spec 02 B189.
pub(super) const MAX_ID_LENGTH: usize = 256;

/// Error message for an id over the limit. Spec 02 B190.
pub(super) const ID_TOO_LONG_MESSAGE: &str = "the id is over the length limit";

/// Check one client supplied id against the limit after the trim. Spec 02 B189.
pub(super) fn id_within_limit(id: &str) -> bool {
    utf16_length(trim_white_space(id)) <= MAX_ID_LENGTH
}
