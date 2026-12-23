//! Entry point for the add step of spec 07 B41. Issue #284 fills this function.

use gpui::Context;

use crate::main_window::MainWindow;
use crate::texts;

pub fn open_add_project(view: &mut MainWindow, cx: &mut Context<MainWindow>) {
    view.home_note = Some(texts::ADD_PROJECT_COMES_TEXT);
    cx.notify();
}
