mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use common::TempHome;
use common::http::{envelope, issue_pass, request, send_command, start_session};
use raktar_launch::{STARTUP_WINDOW_SECONDS, derive_startup_token};
use raktar_server::command_task::CommandSystem;
use raktar_server::http::{HttpServer, HttpState};
use raktar_server::identity::{load_or_create_environment_identity, read_environment_identity};
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::Store;
use raktar_wire::{
    ENVIRONMENT_CARD_REQUEST, KEYBOARD_BINDING_RESET, KEYBOARD_BINDING_SAVE, SERVER_SETTINGS_SAVE,
    SESSION_START,
};
use serde_json::json;

const HOST: &str = "127.0.0.1";
const SECRET: &str = "http-clock-secret-0123456789abcdef";
const BASE_SECONDS: i64 = 1_798_761_600;
const SESSION_LIFETIME_SECONDS: i64 = 30 * 24 * 60 * 60;
const SCOPES: [&str; 5] = [
    "state-read",
    "state-operate",
    "settings-update",
    "providers-configure",
    "files-read",
];

struct TestClock {
    seconds: AtomicI64,
}

impl TestClock {
    fn new(seconds: i64) -> Arc<Self> {
        Arc::new(Self {
            seconds: AtomicI64::new(seconds),
        })
    }

    fn set(&self, seconds: i64) {
        self.seconds.store(seconds, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now(&self) -> Result<ServerTime, ClockError> {
        let seconds = self.seconds.load(Ordering::SeqCst);
        Ok(ServerTime {
            unix_seconds: seconds,
            unix_millis: seconds * 1_000,
            timestamp: "2027-01-01T00:00:00Z".to_string(),
        })
    }
}

struct Rig {
    home: TempHome,
    state: HttpState,
    server: HttpServer,
    port: u16,
    system: CommandSystem,
}

impl Rig {
    async fn spawn(name: &str, clock: Arc<TestClock>) -> Self {
        let home = TempHome::new(name);
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        let store = Store::open(state_home::database_path(&home.path)).expect("open store");
        let system = CommandSystem::start(store, identity.clone()).expect("command system");
        let state = HttpState::new(
            home.path.clone(),
            identity,
            RuntimeState::new(SECRET.to_string()),
            clock,
        );
        let listener = tokio::net::TcpListener::bind((HOST, 0))
            .await
            .expect("bind listener");
        let port = listener.local_addr().expect("local addr").port();
        let server = HttpServer::spawn(listener, state.clone());
        Self {
            home,
            state,
            server,
            port,
            system,
        }
    }

    async fn ready(self) -> Self {
        self.state.mark_ready(self.system.handle());
        self
    }

    async fn shutdown(mut self) {
        self.server.shutdown().await;
        self.system.shutdown().await;
    }
}

fn token_for_window(window: u64) -> String {
    derive_startup_token(SECRET, window).expect("startup token")
}

fn window_of(seconds: i64) -> u64 {
    u64::try_from(seconds).expect("non-negative seconds") / STARTUP_WINDOW_SECONDS
}

fn start_signed_in(rig: &Rig) -> (String, serde_json::Value) {
    let started = start_session(rig.port, &token_for_window(window_of(BASE_SECONDS))).json();
    let token = started["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    (token, started)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_card_returns_503_until_ready_then_200() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("clock-a4", Arc::clone(&clock)).await;
    let card = request(rig.port, "GET", "/v1/environment/card", &[], None);
    assert_eq!(card.status, 503);
    assert_eq!(card.header("retry-after"), Some("1"));
    let envelope = card.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["name"], ENVIRONMENT_CARD_REQUEST);
    assert_eq!(envelope["payload"]["tag"], "unavailable");
    assert_eq!(envelope["payload"]["retryable"], true);
    let early_start = start_session(rig.port, &token_for_window(window_of(BASE_SECONDS)));
    assert_eq!(early_start.status, 503);
    assert_eq!(early_start.header("retry-after"), Some("1"));
    assert_eq!(early_start.json()["payload"]["tag"], "unavailable");

    let rig = rig.ready().await;
    let ready = request(rig.port, "GET", "/v1/environment/card", &[], None);
    assert_eq!(ready.status, 200);
    let payload = &ready.json()["payload"];
    assert_eq!(
        payload["environment_identity"],
        read_environment_identity(&rig.home.path).expect("identity")
    );
    assert_eq!(payload["protocol_version"], 1);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a4_unknown_route_returns_503_before_readiness_and_404_after() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("clock-a4-unknown", Arc::clone(&clock)).await;
    let early = request(rig.port, "GET", "/v1/unknown", &[], None);
    assert_eq!(early.status, 503);
    assert_eq!(early.header("retry-after"), Some("1"));
    assert_eq!(early.json()["payload"]["tag"], "unavailable");
    let rig = rig.ready().await;
    let missing = request(rig.port, "GET", "/v1/unknown", &[], None);
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json()["payload"]["tag"], "not-found");
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e1_bad_or_expired_startup_tokens_get_401_and_keep_the_active_session() {
    let window = 12_345_u64;
    let seconds = i64::try_from(window * STARTUP_WINDOW_SECONDS + 17).expect("seconds");
    let clock = TestClock::new(seconds);
    let rig = Rig::spawn("clock-e1", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let good = token_for_window(window);
    for adjacent in [window - 1, window + 1] {
        let response = start_session(rig.port, &token_for_window(adjacent));
        assert_eq!(response.status, 200, "window {adjacent}");
    }
    let far = token_for_window(window + 2);
    let expired = start_session(rig.port, &far);
    assert_eq!(expired.status, 401);
    assert_eq!(expired.json()["payload"]["tag"], "unauthenticated");
    let wrong = derive_startup_token("other-secret-0123456789abcdef", window).expect("wrong token");
    assert_eq!(start_session(rig.port, &wrong).status, 401);
    let missing = envelope("command", Some("session-1"), SESSION_START, json!({}));
    let missing_response = request(
        rig.port,
        "POST",
        "/v1/session/start",
        &[("Content-Type", "application/json")],
        Some(&missing),
    );
    assert_eq!(missing_response.status, 401);
    assert_eq!(missing_response.json()["payload"]["tag"], "unauthenticated");

    let started = start_session(rig.port, &good).json();
    let session_token = started["payload"]["session_token"]
        .as_str()
        .expect("session token")
        .to_string();
    assert_eq!(start_session(rig.port, &far).status, 401);
    assert_eq!(issue_pass(rig.port, &session_token).status, 200);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a5_lifetimes_expiry_and_replacement_follow_the_injected_clock() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("clock-a5", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let first = start_session(rig.port, &token_for_window(window_of(BASE_SECONDS))).json();
    let token_one = first["payload"]["session_token"]
        .as_str()
        .expect("first token")
        .to_string();
    assert_eq!(first["payload"]["expires_at"], "2027-01-31T00:00:00Z");
    let pass = issue_pass(rig.port, &token_one).json();
    assert_eq!(pass["payload"]["expires_at"], "2027-01-01T00:05:00Z");

    clock.set(BASE_SECONDS + 60);
    let second = start_session(rig.port, &token_for_window(window_of(BASE_SECONDS + 60))).json();
    let token_two = second["payload"]["session_token"]
        .as_str()
        .expect("second token")
        .to_string();
    assert_ne!(token_one, token_two);
    assert_eq!(second["payload"]["expires_at"], "2027-01-31T00:01:00Z");
    assert_eq!(issue_pass(rig.port, &token_one).status, 401);
    let old_command = send_command(
        rig.port,
        &token_one,
        "cmd-old",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Desk"}),
    );
    assert_eq!(old_command.status, 401);
    assert_eq!(issue_pass(rig.port, &token_two).status, 200);

    clock.set(BASE_SECONDS + 60 + SESSION_LIFETIME_SECONDS - 1);
    assert_eq!(issue_pass(rig.port, &token_two).status, 200);
    clock.set(BASE_SECONDS + 60 + SESSION_LIFETIME_SECONDS);
    let expired_pass = issue_pass(rig.port, &token_two);
    assert_eq!(expired_pass.status, 401);
    assert_eq!(expired_pass.json()["payload"]["tag"], "unauthenticated");
    let expired_command = send_command(
        rig.port,
        &token_two,
        "cmd-expired",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Desk"}),
    );
    assert_eq!(expired_command.status, 401);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a8_full_session_holds_every_scope_and_slice_call_succeeds() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("clock-a8", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let (full_token, started) = start_signed_in(&rig);
    let scopes: Vec<String> =
        serde_json::from_value(started["payload"]["scopes"].clone()).expect("scopes");
    assert_eq!(scopes, SCOPES);
    let full_command = send_command(
        rig.port,
        &full_token,
        "cmd-full",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Work Desk"}),
    );
    assert_eq!(full_command.status, 200);
    rig.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e5_missing_scope_gets_scope_denied_and_changes_no_state() {
    let clock = TestClock::new(BASE_SECONDS);
    let rig = Rig::spawn("clock-e5", Arc::clone(&clock))
        .await
        .ready()
        .await;
    let before = request(rig.port, "GET", "/v1/environment/card", &[], None).json();
    rig.state
        .install_test_session(
            "narrowed-token",
            &["state-read", "state-operate"],
            BASE_SECONDS + 1_000,
        )
        .await;
    let denied = send_command(
        rig.port,
        "narrowed-token",
        "cmd-denied",
        SERVER_SETTINGS_SAVE,
        json!({"display_name": "Other Desk"}),
    );
    assert_eq!(denied.status, 403);
    let envelope = denied.json();
    assert_eq!(envelope["kind"], "error");
    assert_eq!(envelope["id"], "cmd-denied");
    assert_eq!(envelope["name"], SERVER_SETTINGS_SAVE);
    assert_eq!(envelope["payload"]["tag"], "scope-denied");
    assert_eq!(envelope["payload"]["retryable"], false);
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        "settings-update"
    );
    let after = request(rig.port, "GET", "/v1/environment/card", &[], None).json();
    assert_eq!(
        after["payload"]["display_name"],
        before["payload"]["display_name"]
    );
    let binding_save = send_command(
        rig.port,
        "narrowed-token",
        "cmd-denied-binding-save",
        KEYBOARD_BINDING_SAVE,
        json!({"binding": {"action": "new_thread", "chord": "primary+m"}}),
    );
    assert_eq!(binding_save.status, 403);
    let envelope = binding_save.json();
    assert_eq!(envelope["payload"]["tag"], "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        "settings-update"
    );
    let binding_reset = send_command(
        rig.port,
        "narrowed-token",
        "cmd-denied-binding-reset",
        KEYBOARD_BINDING_RESET,
        json!({
            "default_binding": {"action": "new_thread", "chord": "primary+n"},
            "replaced_binding": {"action": "new_thread", "chord": "primary+m"},
        }),
    );
    assert_eq!(binding_reset.status, 403);
    let envelope = binding_reset.json();
    assert_eq!(envelope["payload"]["tag"], "scope-denied");
    assert_eq!(
        envelope["payload"]["details"]["required_scope"],
        "settings-update"
    );
    rig.shutdown().await;
}
