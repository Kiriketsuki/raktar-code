use raktar_messages::{LocalAgentEnvironmentVariable, LocalAgentSettings};

pub const STREAM: &str = "environment:env-1";
pub const TIME: &str = "2026-12-21T16:00:00Z";

pub fn variable(name: &str, value: &str, sensitive: bool) -> LocalAgentEnvironmentVariable {
    LocalAgentEnvironmentVariable {
        name: name.to_string(),
        value: value.to_string(),
        sensitive,
        redacted: false,
    }
}

pub fn settings(environment: Vec<LocalAgentEnvironmentVariable>) -> LocalAgentSettings {
    LocalAgentSettings {
        enabled: true,
        display_name: None,
        executable: "  agent  ".to_string(),
        arguments: vec!["--models".to_string(), "a=Model A".to_string()],
        environment,
    }
}

pub fn named_settings(display_name: Option<&str>) -> LocalAgentSettings {
    let mut settings = settings(Vec::new());
    settings.display_name = display_name.map(str::to_string);
    settings
}
