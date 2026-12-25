//! Pure and real-server integration tests for keyboard bindings of spec 15.

#[path = "keyboard_bindings_rules/binding_rules.rs"]
mod binding_rules;
#[path = "keyboard_bindings_rules/conflict.rs"]
mod conflict;
#[path = "keyboard_bindings_rules/key_routing.rs"]
mod key_routing;
#[path = "keyboard_bindings_rules/model.rs"]
mod model;
#[path = "keyboard_bindings_rules/model_fixes.rs"]
mod model_fixes;
#[path = "keyboard_bindings_rules/real_server.rs"]
mod real_server;
#[path = "keyboard_bindings_rules/recording.rs"]
mod recording;
