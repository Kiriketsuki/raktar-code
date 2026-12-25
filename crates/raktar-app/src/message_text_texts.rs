//! Texts of the message text view.

pub const WRAP_CONTROL_LABEL: &str = "Line wrap";
pub const WRAP_ON: &str = "Wrap on";
pub const WRAP_OFF: &str = "Wrap off";
pub const COPY_CONTROL_LABEL: &str = "Copy code";
pub const COPY_CODE: &str = "Copy";
pub const COPY_DONE: &str = "Copied";
pub const CODE_BLOCK_ROLE_LABEL: &str = "Code block";
pub const TABLE_ROLE_LABEL: &str = "Table";
pub const LINK_HINT_PREFIX: &str = "Target";

pub const fn wrap_label(wrap: bool) -> &'static str {
    if wrap { WRAP_ON } else { WRAP_OFF }
}

pub const fn copy_label(copied: bool) -> &'static str {
    if copied { COPY_DONE } else { COPY_CODE }
}

pub const fn copy_control_label(copied: bool) -> &'static str {
    if copied {
        COPY_DONE
    } else {
        COPY_CONTROL_LABEL
    }
}
