//! Shell worker calls for keyboard binding save and reset of spec 15 B33 to B36.

use std::sync::mpsc::Sender;

use raktar_client::{BindingReply, BindingRule, ClientError};
use raktar_wire::{
    KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, PAYLOAD_FIELD_BINDING,
    PAYLOAD_FIELD_DEFAULT_BINDING, PAYLOAD_FIELD_REPLACED_BINDING,
};
use serde_json::{Map, Value};

use crate::app_lifecycle::with_shell;
use crate::command_runner::CommandRunner;
use crate::shell_call_client::ShellCallClient;
use crate::shell_connection::LocalConnectionShell;
#[cfg(any(test, feature = "test-support"))]
use crate::shell_runner::{ShellCommand, ShellHandle};
use crate::shell_runner::{ShellEvent, ShellWorkerError};
#[cfg(any(test, feature = "test-support"))]
use crate::shell_targeted::ExpectedIdentity;
use crate::shell_targeted::{TargetedShellCommand, TargetedShellHandle};

const CLIENT_UNAVAILABLE_MESSAGE: &str = "the connection client is not running";
const BAD_BINDING_RULE_MESSAGE: &str = "the binding rule could not be encoded";
const BAD_BINDING_REPLY_MESSAGE: &str = "the keyboard binding reply is not valid";

pub type BindingCallOutcome = Result<BindingReply, ClientError>;
pub(crate) type BindingSaveCalls = CommandRunner<BindingCallOutcome>;
pub(crate) type BindingResetCalls = CommandRunner<BindingCallOutcome>;

pub(crate) enum BindingShellCommand {
    Save {
        command_id: String,
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    },
    Reset {
        command_id: String,
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    },
}

pub(crate) fn run_binding_shell_command(
    command: BindingShellCommand,
    save_calls: &mut BindingSaveCalls,
    reset_calls: &mut BindingResetCalls,
    shell: &LocalConnectionShell,
    expected_identity: Option<String>,
    events: &Sender<ShellEvent>,
) {
    match command {
        BindingShellCommand::Save {
            command_id,
            binding,
            replaced_binding,
        } => start_binding_save_call(
            save_calls,
            shell,
            expected_identity,
            events,
            command_id,
            binding,
            replaced_binding,
        ),
        BindingShellCommand::Reset {
            command_id,
            default_binding,
            replaced_binding,
        } => start_binding_reset_call(
            reset_calls,
            shell,
            expected_identity,
            events,
            command_id,
            default_binding,
            replaced_binding,
        ),
    }
}

impl TargetedShellHandle<'_> {
    pub fn start_keyboard_binding_save(
        &self,
        command_id: String,
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    ) -> Result<(), ShellWorkerError> {
        let cmd = BindingShellCommand::Save {
            command_id,
            binding,
            replaced_binding,
        };
        self.send_action(TargetedShellCommand::KeyboardBinding(cmd))
    }

    pub fn start_keyboard_binding_reset(
        &self,
        command_id: String,
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    ) -> Result<(), ShellWorkerError> {
        let cmd = BindingShellCommand::Reset {
            command_id,
            default_binding,
            replaced_binding,
        };
        self.send_action(TargetedShellCommand::KeyboardBinding(cmd))
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ShellHandle {
    pub fn start_keyboard_binding_save(
        &self,
        command_id: String,
        binding: BindingRule,
        replaced_binding: Option<BindingRule>,
    ) -> Result<(), ShellWorkerError> {
        let cmd = BindingShellCommand::Save {
            command_id,
            binding,
            replaced_binding,
        };
        self.send_command(ShellCommand::Targeted {
            expected_identity: ExpectedIdentity::Any,
            action: Box::new(TargetedShellCommand::KeyboardBinding(cmd)),
        })
    }

    pub fn start_keyboard_binding_reset(
        &self,
        command_id: String,
        default_binding: BindingRule,
        replaced_binding: BindingRule,
    ) -> Result<(), ShellWorkerError> {
        let cmd = BindingShellCommand::Reset {
            command_id,
            default_binding,
            replaced_binding,
        };
        self.send_command(ShellCommand::Targeted {
            expected_identity: ExpectedIdentity::Any,
            action: Box::new(TargetedShellCommand::KeyboardBinding(cmd)),
        })
    }
}

pub(crate) fn start_keyboard_binding_save(
    cx: &gpui::App,
    command_id: String,
    binding: BindingRule,
    replaced_binding: Option<BindingRule>,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_keyboard_binding_save(command_id, binding, replaced_binding)
    })
}

pub(crate) fn start_keyboard_binding_reset(
    cx: &gpui::App,
    command_id: String,
    default_binding: BindingRule,
    replaced_binding: BindingRule,
) -> bool {
    with_shell(cx, |shell| {
        shell.start_keyboard_binding_reset(command_id, default_binding, replaced_binding)
    })
}

pub(crate) fn start_binding_save_call(
    calls: &mut BindingSaveCalls,
    shell: &LocalConnectionShell,
    expected_identity: Option<String>,
    events: &Sender<ShellEvent>,
    command_id: String,
    binding: BindingRule,
    replaced_binding: Option<BindingRule>,
) {
    let Some(client) = shell.call_client(expected_identity) else {
        emit_save(
            events,
            command_id,
            Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
        );
        return;
    };
    let call_id = command_id.clone();
    calls.start(command_id, async move {
        send_save_binding(&client, &call_id, &binding, replaced_binding.as_ref()).await
    });
}

pub(crate) fn start_binding_reset_call(
    calls: &mut BindingResetCalls,
    shell: &LocalConnectionShell,
    expected_identity: Option<String>,
    events: &Sender<ShellEvent>,
    command_id: String,
    default_binding: BindingRule,
    replaced_binding: BindingRule,
) {
    let Some(client) = shell.call_client(expected_identity) else {
        emit_reset(
            events,
            command_id,
            Err(ClientError::runtime(CLIENT_UNAVAILABLE_MESSAGE)),
        );
        return;
    };
    let call_id = command_id.clone();
    calls.start(command_id, async move {
        send_reset_binding(&client, &call_id, &default_binding, &replaced_binding).await
    });
}

pub(crate) fn poll_binding_calls(
    save_calls: &mut BindingSaveCalls,
    reset_calls: &mut BindingResetCalls,
    events: &Sender<ShellEvent>,
) {
    for (command_id, result) in save_calls.poll_ready() {
        emit_save(events, command_id, result);
    }
    for (command_id, result) in reset_calls.poll_ready() {
        emit_reset(events, command_id, result);
    }
}

async fn send_save_binding(
    client: &ShellCallClient,
    command_id: &str,
    binding: &BindingRule,
    replaced_binding: Option<&BindingRule>,
) -> BindingCallOutcome {
    let mut payload = Map::new();
    payload.insert(PAYLOAD_FIELD_BINDING.to_string(), encode_rule(binding)?);
    if let Some(replaced) = replaced_binding {
        payload.insert(
            PAYLOAD_FIELD_REPLACED_BINDING.to_string(),
            encode_rule(replaced)?,
        );
    }
    let reply = client
        .command(command_id, KEYBOARD_BINDING_SAVE, Value::Object(payload))
        .await?;
    decode_reply(reply)
}

async fn send_reset_binding(
    client: &ShellCallClient,
    command_id: &str,
    default_binding: &BindingRule,
    replaced_binding: &BindingRule,
) -> BindingCallOutcome {
    let mut payload = Map::new();
    payload.insert(
        PAYLOAD_FIELD_DEFAULT_BINDING.to_string(),
        encode_rule(default_binding)?,
    );
    payload.insert(
        PAYLOAD_FIELD_REPLACED_BINDING.to_string(),
        encode_rule(replaced_binding)?,
    );
    let reply = client
        .command(command_id, KEYBOARD_BINDING_RESET, Value::Object(payload))
        .await?;
    decode_reply(reply)
}

fn encode_rule(rule: &BindingRule) -> Result<Value, ClientError> {
    serde_json::to_value(rule).map_err(|_| ClientError::protocol(BAD_BINDING_RULE_MESSAGE))
}

fn decode_reply(value: Value) -> BindingCallOutcome {
    serde_json::from_value(value).map_err(|_| ClientError::protocol(BAD_BINDING_REPLY_MESSAGE))
}

fn emit_save(events: &Sender<ShellEvent>, command_id: String, result: BindingCallOutcome) {
    let _ = events.send(ShellEvent::KeyboardBindingSave { command_id, result });
}

fn emit_reset(events: &Sender<ShellEvent>, command_id: String, result: BindingCallOutcome) {
    let _ = events.send(ShellEvent::KeyboardBindingReset { command_id, result });
}
