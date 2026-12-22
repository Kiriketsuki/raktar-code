mod support;

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{
    SessionConfigOption, SessionConfigSelectOption, SessionConfigSelectOptions, SessionMode,
    SessionModeState,
};
use raktar_provider_acp::{
    AcpOptions, ConfigChoice, ConfigOption, ConfigOptionKind, MAX_CHOICES,
    MAX_CONFIG_DESCRIPTION_CODE_UNITS, MAX_CONFIG_LABEL_CODE_UNITS, MAX_CONFIG_OPTIONS,
    MAX_OPTION_ID_CODE_UNITS, SessionModes, SessionStart,
};

use support::scripted::{ScriptOptions, run_scripted_scenario};

fn scripted_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn open_with(
    options: Option<Vec<SessionConfigOption>>,
    modes: Option<SessionModeState>,
) -> SessionStart {
    let folder = scripted_folder();
    let script = ScriptOptions {
        config_options: options,
        modes,
        ..ScriptOptions::default()
    };
    let (session, _log) = run_scripted_scenario(script, AcpOptions::default(), {
        let folder = folder.clone();
        async move |connection| {
            let mut connection = connection.expect("connection");
            let _initialize = connection.initialize().await.expect("initialize");
            let session = connection
                .open_session(&folder)
                .await
                .expect("open session");
            connection.close().expect("close");
            session
        }
    });
    session
}

fn select_option(
    id: &str,
    name: &str,
    current: &str,
    choices: Vec<SessionConfigSelectOption>,
) -> SessionConfigOption {
    SessionConfigOption::select(
        id.to_owned(),
        name.to_owned(),
        current.to_owned(),
        SessionConfigSelectOptions::Ungrouped(choices),
    )
}

fn choice(value: &str, name: &str) -> SessionConfigSelectOption {
    SessionConfigSelectOption::new(value.to_owned(), name.to_owned())
}

fn select_kind(option: &ConfigOption) -> (&str, &[ConfigChoice]) {
    match &option.kind {
        ConfigOptionKind::Select { current, choices } => (current.as_str(), choices.as_slice()),
        other => panic!("expected select option, got {other:?}"),
    }
}

#[test]
// Spec 05 B152, B153. Input limits row: Configuration choices: number of options.
fn config_options_keep_at_most_16_and_ignore_later() {
    let make = |count: usize| {
        Some(
            (0..count)
                .map(|index| {
                    select_option(
                        &format!("opt-{index}"),
                        &format!("Option {index}"),
                        "v",
                        vec![choice("v", "Value")],
                    )
                })
                .collect::<Vec<_>>(),
        )
    };

    let at_bound = open_with(make(MAX_CONFIG_OPTIONS), None);
    assert_eq!(at_bound.config_options.len(), MAX_CONFIG_OPTIONS);

    let over_bound = open_with(make(MAX_CONFIG_OPTIONS + 1), None);
    let ids: Vec<&str> = over_bound
        .config_options
        .iter()
        .map(|option| option.id.as_str())
        .collect();
    assert_eq!(ids.len(), MAX_CONFIG_OPTIONS);
    assert_eq!(ids.first().copied(), Some("opt-0"));
    assert_eq!(ids.last().copied(), Some("opt-15"));
    assert!(!ids.contains(&"opt-16"));
}

#[test]
// Spec 05 B152, B153. Input limits row: Configuration choices: option id.
fn config_option_id_bound_drops_bad_and_duplicate_options() {
    let at_bound = "a".repeat(MAX_OPTION_ID_CODE_UNITS);
    let over_bound = "b".repeat(MAX_OPTION_ID_CODE_UNITS + 1);
    let options = vec![
        select_option(&at_bound, "at bound", "v", vec![choice("v", "Value")]),
        select_option(&over_bound, "over bound", "v", vec![choice("v", "Value")]),
        select_option("", "empty", "v", vec![choice("v", "Value")]),
        select_option(" leading", "leading space", "v", vec![choice("v", "Value")]),
        select_option(
            "trailing ",
            "trailing space",
            "v",
            vec![choice("v", "Value")],
        ),
        select_option("dup", "first", "v", vec![choice("v", "Value")]),
        select_option("dup", "second", "v", vec![choice("v", "Value")]),
    ];
    let session = open_with(Some(options), None);
    let options: Vec<&ConfigOption> = session.config_options.iter().collect();
    let ids: Vec<&str> = options.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(ids, [at_bound.as_str(), "dup"]);
    assert_eq!(options[0].name, "at bound");
    assert_eq!(options[1].name, "first");
}

#[test]
// Spec 05 B152, B153, B155. Input limits row: Configuration choices: label and description.
fn config_labels_and_descriptions_trim_then_cut() {
    let long_label = "x".repeat(MAX_CONFIG_LABEL_CODE_UNITS + 1);
    let long_description = "y".repeat(MAX_CONFIG_DESCRIPTION_CODE_UNITS + 1);
    let options = vec![
        select_option(
            "opt",
            "   ",
            "v1",
            vec![
                choice("v1", "  choice label  ").description("  choice description  "),
                choice("v2", "   "),
                choice("", "   "),
                choice("v3", &long_label),
                choice("v4", "long desc").description(&long_description),
            ],
        )
        .description("  option description  "),
        select_option(
            "long",
            &format!("  {long_label}  "),
            "v",
            vec![choice("v", "Value")],
        )
        .description(format!("  {long_description}  ")),
    ];
    let session = open_with(Some(options), None);
    let option = &session.config_options[0];
    assert_eq!(option.name, "opt");
    assert_eq!(option.description.as_deref(), Some("option description"));
    let (_, choices) = select_kind(option);
    assert_eq!(choices.len(), 5);
    assert_eq!(choices[0].name, "choice label");
    assert_eq!(
        choices[0].description.as_deref(),
        Some("choice description")
    );
    assert_eq!(choices[1].name, "v2");
    assert_eq!(choices[2].value, "");
    assert_eq!(choices[2].name, "opt");
    assert_eq!(choices[3].name.len(), MAX_CONFIG_LABEL_CODE_UNITS);
    assert_eq!(choices[3].name, "x".repeat(MAX_CONFIG_LABEL_CODE_UNITS));
    assert_eq!(
        choices[4].description.as_deref().map(str::len),
        Some(MAX_CONFIG_DESCRIPTION_CODE_UNITS)
    );
    let long_option = &session.config_options[1];
    assert_eq!(long_option.name.len(), MAX_CONFIG_LABEL_CODE_UNITS);
    assert_eq!(
        long_option.description.as_deref().map(str::len),
        Some(MAX_CONFIG_DESCRIPTION_CODE_UNITS)
    );
}

#[test]
// Spec 05 B152, B153, B155. Input limits row: Configuration choices: label and description.
fn config_labels_and_descriptions_at_bound_stay_whole() {
    let label = "L".repeat(MAX_CONFIG_LABEL_CODE_UNITS);
    let description = "D".repeat(MAX_CONFIG_DESCRIPTION_CODE_UNITS);
    let options = vec![
        select_option(
            "opt",
            &label,
            "v1",
            vec![choice("v1", &label).description(description.clone())],
        )
        .description(description.clone()),
    ];
    let session = open_with(Some(options), None);
    let option = &session.config_options[0];
    assert_eq!(option.name, label);
    assert_eq!(option.description.as_deref(), Some(description.as_str()));
    let (_, choices) = select_kind(option);
    assert_eq!(choices[0].name, label);
    assert_eq!(
        choices[0].description.as_deref(),
        Some(description.as_str())
    );
}

#[test]
// Spec 05 B152, B153. Input limits row: Mode and config option: choice value.
fn config_choice_values_allow_empty_and_drop_bad_or_duplicate() {
    let at_bound = "v".repeat(MAX_OPTION_ID_CODE_UNITS);
    let over_bound = "w".repeat(MAX_OPTION_ID_CODE_UNITS + 1);
    let choices = vec![
        choice(&at_bound, "at bound"),
        choice(&over_bound, "over bound"),
        choice(" bad", "leading"),
        choice("bad ", "trailing"),
        choice("dup", "first dup"),
        choice("dup", "second dup"),
        choice("", "empty"),
        choice("", "second empty"),
    ];
    let session = open_with(
        Some(vec![select_option("opt", "Option", "v", choices)]),
        None,
    );
    let (_, choices) = select_kind(&session.config_options[0]);
    let values: Vec<&str> = choices.iter().map(|entry| entry.value.as_str()).collect();
    assert_eq!(values, [at_bound.as_str(), "dup", ""]);
    assert_eq!(choices[1].name, "first dup");
    assert_eq!(choices[2].name, "empty");
}

#[test]
// Spec 05 B152, B153. Input limits row: Mode and config option: number of choices.
fn config_choices_keep_64_and_add_current_past_the_limit() {
    let choices = |count: usize| {
        (0..count)
            .map(|index| choice(&format!("c-{index}"), &format!("Choice {index}")))
            .collect::<Vec<_>>()
    };

    let at_bound = open_with(
        Some(vec![select_option(
            "opt",
            "Option",
            "c-0",
            choices(MAX_CHOICES),
        )]),
        None,
    );
    let (_, kept) = select_kind(&at_bound.config_options[0]);
    assert_eq!(kept.len(), MAX_CHOICES);

    let over_with_current_inside = open_with(
        Some(vec![select_option(
            "opt",
            "Option",
            "c-0",
            choices(MAX_CHOICES + 1),
        )]),
        None,
    );
    let (_, kept) = select_kind(&over_with_current_inside.config_options[0]);
    assert_eq!(kept.len(), MAX_CHOICES);
    assert_eq!(kept[0].value, "c-0");

    let current_past = "c-64";
    let over_with_current_past = open_with(
        Some(vec![select_option(
            "opt",
            "Option",
            current_past,
            choices(MAX_CHOICES + 1),
        )]),
        None,
    );
    let (_, kept) = select_kind(&over_with_current_past.config_options[0]);
    assert_eq!(kept.len(), MAX_CHOICES + 1);
    assert_eq!(kept[MAX_CHOICES].value, current_past);
    assert_eq!(kept[MAX_CHOICES].name, "Choice 64");
    assert!(
        !kept[..MAX_CHOICES]
            .iter()
            .any(|entry| entry.value == current_past)
    );
}

#[test]
// Spec 05 B152, B153. Input limits row: Modes: current mode id, mode ids and mode names.
fn modes_trim_ids_and_names_and_drop_blank_modes() {
    let modes = SessionModeState::new(
        "  code  ",
        vec![
            SessionMode::new("  code  ", "  Code  "),
            SessionMode::new("   ", "Blank id"),
            SessionMode::new("plan", "   "),
            SessionMode::new("plan", "Plan"),
        ],
    );
    let session = open_with(None, Some(modes));
    assert_eq!(session.modes.current.as_deref(), Some("code"));
    let ids: Vec<&str> = session
        .modes
        .available
        .iter()
        .map(|mode| mode.id.as_str())
        .collect();
    let names: Vec<&str> = session
        .modes
        .available
        .iter()
        .map(|mode| mode.name.as_str())
        .collect();
    assert_eq!(ids, ["code", "plan"]);
    assert_eq!(names, ["Code", "Plan"]);
}

#[test]
// Spec 05 B152, B153. Input limits row: Modes: current mode id, mode ids and mode names.
fn modes_blank_current_or_no_valid_mode_drops_the_mode_data() {
    let blank_current = SessionModeState::new("   ", vec![SessionMode::new("code", "Code")]);
    let session = open_with(None, Some(blank_current));
    assert_eq!(session.modes, SessionModes::default());

    let no_valid_mode = SessionModeState::new(
        "code",
        vec![
            SessionMode::new("  ", "Blank id"),
            SessionMode::new("plan", "  "),
        ],
    );
    let session = open_with(None, Some(no_valid_mode));
    assert_eq!(session.modes, SessionModes::default());
}

#[test]
// Spec 05 B152, B153. Input limits row: Mode and config option: number of choices.
fn modes_keep_64_and_add_current_past_the_limit() {
    let modes = |count: usize| {
        (0..count)
            .map(|index| SessionMode::new(format!("m-{index}"), format!("Mode {index}")))
            .collect::<Vec<_>>()
    };
    let at_bound = SessionModeState::new("m-0", modes(MAX_CHOICES));
    let session = open_with(None, Some(at_bound));
    assert_eq!(session.modes.available.len(), MAX_CHOICES);

    let over = SessionModeState::new("m-64", modes(MAX_CHOICES + 1));
    let session = open_with(None, Some(over));
    assert_eq!(session.modes.available.len(), MAX_CHOICES + 1);
    assert_eq!(session.modes.available[MAX_CHOICES].id, "m-64");
    assert_eq!(session.modes.available[MAX_CHOICES].name, "Mode 64");
}

#[test]
// Spec 05 B152, B153. Input limits row: Mode and config option: choice value.
fn mode_config_option_choices_apply_value_and_count_bounds() {
    let at_bound = "v".repeat(MAX_OPTION_ID_CODE_UNITS);
    let over_bound = "w".repeat(MAX_OPTION_ID_CODE_UNITS + 1);
    let choices = vec![
        choice(&at_bound, "at bound"),
        choice(&over_bound, "over bound"),
        choice("dup", "first dup"),
        choice("dup", "second dup"),
        choice("for mode", "plain"),
    ];
    let option = select_option("mode", "Mode", "for mode", choices)
        .category(agent_client_protocol::v1::schema::SessionConfigOptionCategory::Mode);
    let session = open_with(Some(vec![option]), None);
    let (_, choices) = select_kind(&session.config_options[0]);
    let values: Vec<&str> = choices.iter().map(|entry| entry.value.as_str()).collect();
    assert_eq!(values, [at_bound.as_str(), "dup", "for mode"]);
    assert_eq!(session.modes.current.as_deref(), Some("for mode"));
}
