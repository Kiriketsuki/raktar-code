//! Shared text field model and GPUI view.

mod composer;
mod composition;
mod edit;
mod focus_state;
mod input;
pub mod layout;
pub mod model;
mod mouse;
pub mod moves;
mod paint;
pub mod text;
pub mod undo;

mod render;
mod scroll_bar;
mod view;

pub(crate) use focus_state::{
    any_text_field_focused, install_text_field_focus, non_composer_text_field_focused,
    text_field_composition_open,
};
pub use layout::{FieldLayout, LayoutConfig, TextMetrics, VisibleRow};
pub use model::{FieldMode, ShownRow, TextConfig, TextModel};
pub use moves::{KeyModifiers, MoveCommand, Platform, command_for_key};
pub use scroll_bar::COMPOSER_SCROLL_BAR_ID;
pub use text::{Position, byte_to_utf16_offset, utf16_to_byte_offset};
pub use undo::{TYPING_PAUSE_MS, UNDO_LIMIT_BYTES, UNDO_LIMIT_ENTRIES};
pub use view::{
    PaintMarks, RenderStats, TextEvent, TextFieldProps, TextFieldView, TextKey, TextKeyEvent,
};
