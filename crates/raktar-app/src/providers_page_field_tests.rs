use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use raktar_client::{
    LocalAgentSettingsReply, LocalAgentSettingsUpdate, LocalAgentSettingsView,
    LocalAgentVariableView,
};

use crate::client_ids::random_id_source;
use crate::environment_parts::{LocalAgentSettings, LocalAgentVariable};
use crate::open_parts_state::OpenPartsState;
use crate::providers_form_model::{ProviderAction, ProvidersEvent, SaveRequest};
use crate::providers_form_rows::{RowId, variable_identity_locked};
use crate::providers_page::ProvidersPage;
use crate::providers_page_fields::local_session_environment;
use crate::shortcuts::{GPUI_PRIMARY_MACOS, GPUI_PRIMARY_OTHER, Platform};
use crate::text_field::TextFieldView;

fn variable(
    name: &str,
    value: Option<&str>,
    sensitive: bool,
    redacted: bool,
) -> LocalAgentVariable {
    LocalAgentVariable {
        name: name.to_string(),
        value: value.map(str::to_string),
        sensitive,
        redacted,
    }
}

fn stored(variables: Vec<LocalAgentVariable>) -> LocalAgentSettings {
    LocalAgentSettings {
        provider_id: "local-acp".to_string(),
        enabled: true,
        display_name: Some("Agent".to_string()),
        executable: "agent".to_string(),
        arguments: Vec::new(),
        environment_variables: variables,
    }
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn open_page(
    cx: &mut TestAppContext,
    settings: LocalAgentSettings,
) -> (Entity<ProvidersPage>, VisualTestContext) {
    let open_parts = cx.update(|cx| cx.new(|_| OpenPartsState::new()));
    let (page, mut visual) = cx.add_window_view(move |_, cx| ProvidersPage::new(cx, open_parts));
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    page.update(&mut visual, |page, cx| {
        page.apply_from_main(
            ProvidersEvent::Environment(local_session_environment(true, "Work".to_string())),
            cx,
        );
        page.apply_from_main(ProvidersEvent::StoredSettings(settings), cx);
        page.open_page(cx);
    });
    draw(&mut visual);
    (page, visual)
}

fn value_field(
    page: &Entity<ProvidersPage>,
    cx: &mut VisualTestContext,
    id: RowId,
) -> Entity<TextFieldView> {
    page.read_with(cx, |page, _| {
        page.variable_values
            .get(&id)
            .expect("value field")
            .entity
            .clone()
    })
}

fn focus_and_type(cx: &mut VisualTestContext, field: &Entity<TextFieldView>, text: &str) {
    field.update_in(cx, |field, window, cx| field.focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes(text);
    cx.run_until_parked();
    draw(cx);
}

fn reply_event(command_id: &str, input: &LocalAgentSettingsUpdate) -> ProvidersEvent {
    let variables = input
        .environment_variables
        .iter()
        .map(|variable| {
            let (value, sensitive, redacted) = if variable.sensitive {
                if variable.redacted || !variable.value.is_empty() {
                    (None, true, true)
                } else {
                    (None, true, false)
                }
            } else {
                (Some(variable.value.clone()), false, false)
            };
            LocalAgentVariableView {
                name: variable.name.clone(),
                value,
                sensitive,
                redacted,
            }
        })
        .collect();
    ProvidersEvent::SaveReply {
        command_id: command_id.to_string(),
        result: Ok(LocalAgentSettingsReply {
            cursor: 1,
            settings: LocalAgentSettingsView {
                provider_id: "local-acp".to_string(),
                enabled: input.enabled,
                display_name: input.display_name.clone(),
                executable: input.executable.clone(),
                arguments: input.arguments.clone(),
                environment_variables: variables,
            },
        }),
    }
}

fn submit(
    page: &Entity<ProvidersPage>,
    cx: &mut VisualTestContext,
    event: ProvidersEvent,
) -> SaveRequest {
    page.update(cx, |page, cx| {
        let mut source = random_id_source;
        let actions = page.model.apply_in_place(event, &mut source);
        cx.notify();
        actions
            .into_iter()
            .find_map(|action| match action {
                ProviderAction::Save(request) => Some(request),
                _ => None,
            })
            .expect("save request")
    })
}

fn accept(page: &Entity<ProvidersPage>, cx: &mut VisualTestContext, request: &SaveRequest) {
    page.update(cx, |page, cx| {
        let mut source = random_id_source;
        let actions = page.model.apply_in_place(
            reply_event(&request.command_id, &request.input),
            &mut source,
        );
        assert!(actions.is_empty());
        cx.notify();
    });
    draw(cx);
}

fn primary_key(key: &str) -> String {
    let primary = match Platform::current() {
        Platform::MacOs => GPUI_PRIMARY_MACOS,
        Platform::Other => GPUI_PRIMARY_OTHER,
    };
    format!("{primary}-{key}")
}

fn assert_empty_and_locked(
    page: &Entity<ProvidersPage>,
    cx: &mut VisualTestContext,
    field: &Entity<TextFieldView>,
    id: RowId,
) {
    let (value, hidden, undo, redo) = field.read_with(cx, |field, _| {
        (
            field.value(),
            field.hidden(),
            field.undo_depth(),
            field.redo_depth(),
        )
    });
    assert_eq!(value, "");
    assert!(hidden);
    assert_eq!(undo, 0);
    assert_eq!(redo, 0);
    let locked = page.read_with(cx, |page, _| {
        page.model
            .variables()
            .iter()
            .find(|row| row.id == id)
            .is_some_and(variable_identity_locked)
    });
    assert!(locked);
}

fn press_history_key(
    page: &Entity<ProvidersPage>,
    cx: &mut VisualTestContext,
    field: &Entity<TextFieldView>,
    id: RowId,
    key: &str,
) {
    field.update_in(cx, |field, window, cx| field.focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes(&primary_key(key));
    cx.run_until_parked();
    draw(cx);
    assert_empty_and_locked(page, cx, field, id);
}

#[gpui::test]
fn o1_b200_saved_secret_stays_empty_and_locked_after_undo_and_redo(cx: &mut TestAppContext) {
    let settings = stored(vec![variable("API_TOKEN", None, true, true)]);
    let (page, mut visual) = open_page(cx, settings);
    let id = page.read_with(&mut visual, |page, _| page.model.variables()[0].id);
    let field = value_field(&page, &mut visual, id);
    focus_and_type(&mut visual, &field, "secret");
    let request = submit(
        &page,
        &mut visual,
        ProvidersEvent::VariableValueSubmitted(id),
    );
    accept(&page, &mut visual, &request);
    assert_empty_and_locked(&page, &mut visual, &field, id);
    press_history_key(&page, &mut visual, &field, id, "z");
    press_history_key(&page, &mut visual, &field, id, "shift-z");
}

#[gpui::test]
fn o1_b200_plain_to_sensitive_save_clears_secret_history(cx: &mut TestAppContext) {
    let settings = stored(vec![variable("API", Some("v1"), false, false)]);
    let (page, mut visual) = open_page(cx, settings);
    let id = page.read_with(&mut visual, |page, _| page.model.variables()[0].id);
    let field = value_field(&page, &mut visual, id);
    field.update_in(&mut visual, |field, window, cx| {
        field.set_value("", window, cx);
    });
    draw(&mut visual);
    focus_and_type(&mut visual, &field, "secret");
    let request = submit(
        &page,
        &mut visual,
        ProvidersEvent::VariableSensitiveToggled(id, true),
    );
    accept(&page, &mut visual, &request);
    assert_empty_and_locked(&page, &mut visual, &field, id);
    press_history_key(&page, &mut visual, &field, id, "z");
    press_history_key(&page, &mut visual, &field, id, "shift-z");
}
