use std::time::Instant;

use crate::common;
use crate::engine_support::{
    FRAME_TIMEOUT, command_response, expect_frame, open_socket, subscribe,
};
use raktar_core::LOCAL_PROVIDER_ID;
use raktar_wire::{EnvelopeKind, LOCAL_AGENT_SETTINGS_UPDATE};
use serde_json::{Value, json};

pub const MODEL_PAIR_ARG: &str = "a=Alpha,b=Beta";
pub const HTTP_OK: u16 = 200;

fn wait_provider_ready(client: &mut common::ws::WebSocketClient) {
    let deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for ready");
        let frame = expect_frame(client);
        if frame.kind == EnvelopeKind::Update
            && frame.name == "environment"
            && frame.payload["part"] == "provider_records"
            && frame.payload["value"][0]["status"] == "ready"
        {
            return;
        }
    }
}

pub fn configure_agent(port: u16, session: &str, settings: Value) {
    let mut client = open_socket(port, session);
    subscribe(&mut client, "env-sub", "environment", json!({}));
    let snapshot = expect_frame(&mut client);
    assert_eq!(snapshot.kind, EnvelopeKind::Snapshot);
    let saved = command_response(
        port,
        session,
        "cmd-settings-agent",
        LOCAL_AGENT_SETTINGS_UPDATE,
        settings,
    );
    assert_eq!(saved.status, HTTP_OK);
    wait_provider_ready(&mut client);
}

pub fn assert_check_reply_ready(envelope: &Value) {
    assert!(envelope["payload"]["cursor"].as_i64().is_some());
    assert_eq!(
        envelope["payload"]["provider_records"][0]["provider_id"],
        LOCAL_PROVIDER_ID
    );
    assert_eq!(
        envelope["payload"]["provider_records"][0]["status"],
        "ready"
    );
}

pub fn local_provider_payload() -> Value {
    json!({"provider_id": LOCAL_PROVIDER_ID})
}
