//! Shared text field model and GPUI view.

pub mod layout;
pub mod model;
pub mod moves;
pub mod text;
pub mod undo;

mod render;
mod view;

pub use layout::{FieldLayout, LayoutConfig, TextMetrics, VisibleRow};
pub use model::{FieldMode, TextConfig, TextModel};
pub use moves::{KeyModifiers, MoveCommand, Platform, command_for_key};
pub use text::{Position, byte_to_utf16_offset, utf16_to_byte_offset};
pub use undo::{TYPING_PAUSE_MS, UNDO_LIMIT_BYTES, UNDO_LIMIT_ENTRIES};
pub use view::{RenderStats, TextEvent, TextFieldProps, TextFieldView, TextKey, TextKeyEvent};
