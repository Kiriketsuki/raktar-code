use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use raktar_launch::{STARTUP_WINDOW_SECONDS, derive_startup_token};
use raktar_server::command_task::CommandSystem;
use raktar_server::http::{FileContentHook, HttpServer, HttpState};
use raktar_server::identity::load_or_create_environment_identity;
use raktar_server::runtime::RuntimeState;
use raktar_server::state_home;
use raktar_server::timestamp::{Clock, ClockError, ServerTime};
use raktar_store::Store;

use super::TempHome;

pub const RIG_SECRET: &str = "socket-rig-secret-0123456789abcdef";
pub const HOST: &str = "127.0.0.1";

pub struct TestClock {
    seconds: AtomicI64,
}

impl TestClock {
    pub fn new(seconds: i64) -> Arc<Self> {
        Arc::new(Self {
            seconds: AtomicI64::new(seconds),
        })
    }

    pub fn set(&self, seconds: i64) {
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

pub fn token_for_seconds(seconds: i64) -> String {
    let window = u64::try_from(seconds).expect("non-negative seconds") / STARTUP_WINDOW_SECONDS;
    derive_startup_token(RIG_SECRET, window).expect("startup token")
}

pub struct Rig {
    pub home: TempHome,
    pub state: HttpState,
    pub server: HttpServer,
    pub port: u16,
    pub system: CommandSystem,
}

impl Rig {
    pub async fn spawn(name: &str, clock: Arc<TestClock>) -> Self {
        Self::spawn_in(TempHome::new(name), clock).await
    }

    pub async fn spawn_in(home: TempHome, clock: Arc<TestClock>) -> Self {
        Self::spawn_configured(home, clock, None, None).await
    }

    pub async fn spawn_with_socket_timing(
        name: &str,
        clock: Arc<TestClock>,
        keep_alive: Duration,
        finish_limit: Duration,
    ) -> Self {
        let home = TempHome::new(name);
        Self::spawn_configured(home, clock, Some((keep_alive, finish_limit)), None).await
    }

    pub async fn spawn_with_file_content_hook(
        name: &str,
        clock: Arc<TestClock>,
        hook: FileContentHook,
    ) -> Self {
        let home = TempHome::new(name);
        Self::spawn_configured(home, clock, None, Some(hook)).await
    }

    async fn spawn_configured(
        home: TempHome,
        clock: Arc<TestClock>,
        timing: Option<(Duration, Duration)>,
        file_content_hook: Option<FileContentHook>,
    ) -> Self {
        let identity = load_or_create_environment_identity(&home.path).expect("identity");
        let store = Store::open(state_home::database_path(&home.path)).expect("open store");
        let system = CommandSystem::start(store, identity.clone()).expect("command system");
        let mut state = HttpState::new(
            home.path.clone(),
            identity,
            RuntimeState::new(RIG_SECRET.to_string()),
            clock,
        );
        if let Some((keep_alive, finish_limit)) = timing {
            state = state.with_socket_timing(keep_alive, finish_limit);
        }
        if let Some(hook) = file_content_hook {
            state = state.with_file_content_hook(hook);
        }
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

    pub async fn ready(self) -> Self {
        self.state.mark_ready(self.system.handle());
        self
    }

    pub async fn shutdown(mut self) {
        self.server.shutdown().await;
        self.system.shutdown().await;
    }
}
