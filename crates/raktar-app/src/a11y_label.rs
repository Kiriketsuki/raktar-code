//! Shared screen-reader label helper for Windows, macOS and Linux. Spec 08 B70.

use gpui::{Role, SharedString, StatefulInteractiveElement};

/// Give an element the Label role with both label text and value.
///
/// AccessKit reads a Windows UIA label name from value, while keeping aria_label
/// aligned preserves cross-platform label text and accessibility tree checks.
pub fn as_accessible_label<E: StatefulInteractiveElement>(
    element: E,
    text: impl Into<SharedString>,
) -> E {
    let text: SharedString = text.into();
    element
        .role(Role::Label)
        .aria_label(text.clone())
        .aria_value(text)
}
