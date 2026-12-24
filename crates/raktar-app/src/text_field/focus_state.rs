use gpui::{App, FocusHandle, Global, Window};

#[derive(Default)]
struct TextFieldFocus {
    focused: Vec<FocusHandle>,
    non_composer: Option<FocusHandle>,
    composing: Vec<FocusHandle>,
}

impl Global for TextFieldFocus {}

pub(crate) fn install_text_field_focus(cx: &mut App) {
    if cx.try_global::<TextFieldFocus>().is_none() {
        cx.set_global(TextFieldFocus::default());
    }
}

pub(crate) fn any_text_field_focused(window: &Window, cx: &App) -> bool {
    text_field_composition_open(window, cx)
        || cx
            .try_global::<TextFieldFocus>()
            .is_some_and(|state| state.focused.iter().any(|handle| handle.is_focused(window)))
}

pub(crate) fn non_composer_text_field_focused(window: &Window, cx: &App) -> bool {
    cx.try_global::<TextFieldFocus>()
        .and_then(|state| state.non_composer.as_ref())
        .is_some_and(|handle| handle.is_focused(window))
}

pub(crate) fn text_field_composition_open(window: &Window, cx: &App) -> bool {
    let Some(focused) = window.focused(cx) else {
        return false;
    };
    cx.try_global::<TextFieldFocus>()
        .is_some_and(|state| state.composing.iter().any(|handle| handle == &focused))
}

pub(super) fn set_text_field_focus(cx: &mut App, handle: FocusHandle) {
    install_text_field_focus(cx);
    let list = &mut cx.global_mut::<TextFieldFocus>().focused;
    if !list.iter().any(|item| item == &handle) {
        list.push(handle);
    }
}

pub(super) fn clear_text_field_focus(cx: &mut App, handle: &FocusHandle) {
    if cx.try_global::<TextFieldFocus>().is_some() {
        cx.global_mut::<TextFieldFocus>()
            .focused
            .retain(|item| item != handle);
    }
}

pub(super) fn set_non_composer_focus(cx: &mut App, handle: FocusHandle) {
    if cx.try_global::<TextFieldFocus>().is_some() {
        cx.global_mut::<TextFieldFocus>().non_composer = Some(handle);
    }
}

pub(super) fn clear_non_composer_focus(cx: &mut App, handle: &FocusHandle) {
    if cx.try_global::<TextFieldFocus>().is_some() {
        let state = cx.global_mut::<TextFieldFocus>();
        if state.non_composer.as_ref() == Some(handle) {
            state.non_composer = None;
        }
    }
}

pub(super) fn set_composition_state(cx: &mut App, handle: &FocusHandle, composing: bool) {
    install_text_field_focus(cx);
    let list = &mut cx.global_mut::<TextFieldFocus>().composing;
    if composing {
        if !list.iter().any(|item| item == handle) {
            list.push(handle.clone());
        }
    } else {
        list.retain(|item| item != handle);
    }
}
