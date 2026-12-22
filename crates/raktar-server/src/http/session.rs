//! Local desktop session and connection pass state.

use std::fmt;

pub const SESSION_LIFETIME_SECONDS: i64 = 30 * 24 * 60 * 60;
pub const PASS_LIFETIME_SECONDS: i64 = 5 * 60;
pub const MAX_LIVE_PASSES_PER_SESSION: usize = 64;
pub const SCOPE_STATE_READ: &str = "state-read";
pub const SCOPE_STATE_OPERATE: &str = "state-operate";
pub const SCOPE_SETTINGS_UPDATE: &str = "settings-update";
pub const SCOPE_PROVIDERS_CONFIGURE: &str = "providers-configure";
pub const SCOPE_FILES_READ: &str = "files-read";
/// Every scope that a local desktop session holds in Slice 1.
pub const LOCAL_DESKTOP_SCOPES: [&str; 5] = [
    SCOPE_STATE_READ,
    SCOPE_STATE_OPERATE,
    SCOPE_SETTINGS_UPDATE,
    SCOPE_PROVIDERS_CONFIGURE,
    SCOPE_FILES_READ,
];

const SECRET_TOKEN_BYTES: usize = 32;
const SECRET_TOKEN_TEXT_LENGTH: usize = SECRET_TOKEN_BYTES * 2;
const REDACTED: &str = "[redacted]";

/// Failure while handling a session or connection pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionError {
    Unauthenticated,
    TooManyPasses,
    RandomSource,
    Overflow,
    Timestamp,
}

/// Issued local desktop session secret and its visible fields.
#[derive(Clone)]
pub struct SessionGrant {
    pub token: String,
    pub scopes: Vec<String>,
    pub expires_at: i64,
}

/// Issued connection pass secret and its expiry.
#[derive(Clone)]
pub struct IssuedPass {
    pub pass: String,
    pub expires_at: i64,
}

impl fmt::Debug for SessionGrant {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionGrant")
            .field("token", &REDACTED)
            .field("scopes", &self.scopes)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl fmt::Debug for IssuedPass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("IssuedPass")
            .field("pass", &REDACTED)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Session view used for scope checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionAccess {
    scopes: Vec<String>,
}

impl SessionAccess {
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|granted| granted == scope)
    }
}

#[derive(Clone)]
struct SessionRecord {
    token: String,
    scopes: Vec<String>,
    expires_at: i64,
}

#[derive(Clone)]
struct PassRecord {
    pass: String,
    session_token: String,
    expires_at: i64,
}

impl fmt::Debug for SessionRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionRecord")
            .field("token", &REDACTED)
            .field("scopes", &self.scopes)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl fmt::Debug for PassRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PassRecord")
            .field("pass", &REDACTED)
            .field("session_token", &REDACTED)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// In-memory sessions and passes. One session is active at a time.
#[derive(Clone, Default)]
pub struct SessionRegistry {
    active: Option<SessionRecord>,
    passes: Vec<PassRecord>,
    generation: u64,
}

impl fmt::Debug for SessionRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionRegistry")
            .field("active", &self.active)
            .field("passes", &self.passes)
            .field("generation", &self.generation)
            .finish()
    }
}

struct SocketBindingEntry {
    id: u64,
    generation: u64,
    close: tokio::sync::oneshot::Sender<()>,
}

#[derive(Default)]
struct SocketBindings {
    next_id: u64,
    entries: Vec<SocketBindingEntry>,
}

/// Session binding of one open socket channel.
pub struct SocketAccess {
    pub(super) id: u64,
    pub(super) generation: u64,
    pub(super) access: SessionAccess,
    pub(super) close: tokio::sync::oneshot::Receiver<()>,
}

/// Owner of the in-memory session state.
pub struct SessionHandle {
    registry: tokio::sync::Mutex<SessionRegistry>,
    bindings: tokio::sync::Mutex<SocketBindings>,
}

impl SessionHandle {
    pub fn new(registry: SessionRegistry) -> Self {
        Self {
            registry: tokio::sync::Mutex::new(registry),
            bindings: tokio::sync::Mutex::new(SocketBindings::default()),
        }
    }

    pub async fn start_session(
        &self,
        token: String,
        scopes: Vec<String>,
        now_seconds: i64,
    ) -> Result<SessionGrant, SessionError> {
        let (result, generation) = {
            let mut guard = self.registry.lock().await;
            let current = std::mem::take(&mut *guard);
            let (next, result) = start_session(current, token, scopes, now_seconds);
            let generation = next.generation;
            *guard = next;
            (result, generation)
        };
        if result.is_ok() {
            self.close_bindings_except(generation).await;
        }
        result
    }

    pub async fn issue_pass(
        &self,
        session_token: &str,
        pass: String,
        now_seconds: i64,
    ) -> Result<IssuedPass, SessionError> {
        let (result, expired) = {
            let mut guard = self.registry.lock().await;
            let current = std::mem::take(&mut *guard);
            let (next, result) = issue_pass(current, session_token, pass, now_seconds);
            *guard = next;
            (result, expired_active_generation(&guard, now_seconds))
        };
        if let Some(generation) = expired {
            self.close_generation(generation).await;
        }
        result
    }

    pub async fn authenticate(&self, token: &str, now_seconds: i64) -> Option<SessionAccess> {
        let (access, expired) = {
            let guard = self.registry.lock().await;
            let access = authenticate_session(&guard, token, now_seconds);
            (access, expired_active_generation(&guard, now_seconds))
        };
        if let Some(generation) = expired {
            self.close_generation(generation).await;
        }
        access
    }

    pub async fn validate_pass(&self, pass: &str, now_seconds: i64) -> Option<SessionAccess> {
        let (access, expired) = {
            let guard = self.registry.lock().await;
            let access = validate_pass(&guard, pass, now_seconds);
            (access, expired_active_generation(&guard, now_seconds))
        };
        if let Some(generation) = expired {
            self.close_generation(generation).await;
        }
        access
    }

    pub async fn bind_socket(&self, pass: &str, now_seconds: i64) -> Option<SocketAccess> {
        let guard = self.registry.lock().await;
        let Some(access) = validate_pass(&guard, pass, now_seconds) else {
            let expired = expired_active_generation(&guard, now_seconds);
            drop(guard);
            if let Some(generation) = expired {
                self.close_generation(generation).await;
            }
            return None;
        };
        let generation = guard.generation;
        let (close, close_rx) = tokio::sync::oneshot::channel();
        let id = {
            let mut bindings = self.bindings.lock().await;
            let id = bindings.next_id;
            bindings.next_id = bindings.next_id.wrapping_add(1);
            bindings.entries.push(SocketBindingEntry {
                id,
                generation,
                close,
            });
            id
        };
        drop(guard);
        Some(SocketAccess {
            id,
            generation,
            access,
            close: close_rx,
        })
    }

    pub async fn binding_is_current(&self, generation: u64, now_seconds: i64) -> bool {
        let (valid, expired) = {
            let guard = self.registry.lock().await;
            let valid = guard.generation == generation
                && guard
                    .active
                    .as_ref()
                    .is_some_and(|active| now_seconds < active.expires_at);
            let expired = if valid {
                None
            } else if guard.generation == generation {
                expired_active_generation(&guard, now_seconds)
            } else {
                Some(generation)
            };
            (valid, expired)
        };
        if let Some(generation) = expired {
            self.close_generation(generation).await;
        }
        valid
    }

    pub async fn release_socket(&self, id: u64) {
        let mut bindings = self.bindings.lock().await;
        let previous = std::mem::take(&mut bindings.entries);
        bindings.entries = previous
            .into_iter()
            .filter(|entry| entry.id != id)
            .collect();
    }

    async fn close_generation(&self, generation: u64) {
        self.close_bindings(|entry_generation| entry_generation == generation)
            .await;
    }

    async fn close_bindings_except(&self, kept_generation: u64) {
        self.close_bindings(|entry_generation| entry_generation != kept_generation)
            .await;
    }

    async fn close_bindings<F>(&self, should_close: F)
    where
        F: Fn(u64) -> bool,
    {
        let closing = {
            let mut bindings = self.bindings.lock().await;
            let previous = std::mem::take(&mut bindings.entries);
            let mut kept = Vec::new();
            let mut closing = Vec::new();
            for entry in previous {
                if should_close(entry.generation) {
                    closing.push(entry);
                } else {
                    kept.push(entry);
                }
            }
            bindings.entries = kept;
            closing
        };
        for entry in closing {
            if entry.close.send(()).is_err() {
                // The socket task ended before the session close signal.
            }
        }
    }

    #[cfg(feature = "test-support")]
    pub async fn install_session(&self, token: String, scopes: Vec<String>, expires_at: i64) {
        let mut guard = self.registry.lock().await;
        let generation = guard.generation.wrapping_add(1);
        *guard = SessionRegistry {
            active: Some(SessionRecord {
                token,
                scopes,
                expires_at,
            }),
            passes: Vec::new(),
            generation,
        };
    }
}

/// Build the full scope list of a local desktop session.
pub fn local_desktop_scopes() -> Vec<String> {
    LOCAL_DESKTOP_SCOPES
        .iter()
        .map(|scope| (*scope).to_string())
        .collect()
}

/// Read random bytes from the operating system and format them as hex text.
pub fn generate_secret_token() -> Result<String, SessionError> {
    let mut bytes = [0_u8; SECRET_TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| SessionError::RandomSource)?;
    Ok(encode_hex(&bytes))
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(SECRET_TOKEN_TEXT_LENGTH);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// Replace the active session and drop every pass of the old session.
pub fn start_session(
    registry: SessionRegistry,
    token: String,
    scopes: Vec<String>,
    now_seconds: i64,
) -> (SessionRegistry, Result<SessionGrant, SessionError>) {
    let Some(expires_at) = now_seconds.checked_add(SESSION_LIFETIME_SECONDS) else {
        return (registry, Err(SessionError::Overflow));
    };
    let Some(generation) = registry.generation.checked_add(1) else {
        return (registry, Err(SessionError::Overflow));
    };
    let next = SessionRegistry {
        active: Some(SessionRecord {
            token: token.clone(),
            scopes: scopes.clone(),
            expires_at,
        }),
        passes: Vec::new(),
        generation,
    };
    let grant = SessionGrant {
        token,
        scopes,
        expires_at,
    };
    (next, Ok(grant))
}

/// Issue one pass bound to the active session.
pub fn issue_pass(
    registry: SessionRegistry,
    session_token: &str,
    pass: String,
    now_seconds: i64,
) -> (SessionRegistry, Result<IssuedPass, SessionError>) {
    if authenticate_session(&registry, session_token, now_seconds).is_none() {
        return (registry, Err(SessionError::Unauthenticated));
    }
    let Some(expires_at) = now_seconds.checked_add(PASS_LIFETIME_SECONDS) else {
        return (registry, Err(SessionError::Overflow));
    };
    let SessionRegistry {
        active,
        passes,
        generation,
    } = registry;
    let mut live_passes: Vec<PassRecord> = passes
        .into_iter()
        .filter(|existing| existing.expires_at > now_seconds)
        .collect();
    if live_passes.len() >= MAX_LIVE_PASSES_PER_SESSION {
        let next = SessionRegistry {
            active,
            passes: live_passes,
            generation,
        };
        return (next, Err(SessionError::TooManyPasses));
    }
    let record = PassRecord {
        pass: pass.clone(),
        session_token: session_token.to_string(),
        expires_at,
    };
    live_passes.push(record);
    let next = SessionRegistry {
        active,
        passes: live_passes,
        generation,
    };
    let issued = IssuedPass { pass, expires_at };
    (next, Ok(issued))
}

/// Check a session token against the active session and clock.
pub fn authenticate_session(
    registry: &SessionRegistry,
    token: &str,
    now_seconds: i64,
) -> Option<SessionAccess> {
    let session = registry.active.as_ref()?;
    if now_seconds >= session.expires_at {
        return None;
    }
    if !constant_time_eq(&session.token, token) {
        return None;
    }
    Some(SessionAccess {
        scopes: session.scopes.clone(),
    })
}

/// Check a pass against its session and clock.
pub fn validate_pass(
    registry: &SessionRegistry,
    pass: &str,
    now_seconds: i64,
) -> Option<SessionAccess> {
    let session = registry.active.as_ref()?;
    if now_seconds >= session.expires_at {
        return None;
    }
    let record = registry
        .passes
        .iter()
        .find(|record| now_seconds < record.expires_at && constant_time_eq(&record.pass, pass))?;
    if !constant_time_eq(&record.session_token, &session.token) {
        return None;
    }
    Some(SessionAccess {
        scopes: session.scopes.clone(),
    })
}

fn expired_active_generation(registry: &SessionRegistry, now_seconds: i64) -> Option<u64> {
    let active = registry.active.as_ref()?;
    (now_seconds >= active.expires_at).then_some(registry.generation)
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let difference = left
        .iter()
        .zip(right.iter())
        .fold(0_u8, |acc, (a, b)| acc | (a ^ b));
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::{
        LOCAL_DESKTOP_SCOPES, MAX_LIVE_PASSES_PER_SESSION, PASS_LIFETIME_SECONDS,
        SESSION_LIFETIME_SECONDS, SessionError, SessionRegistry, authenticate_session, issue_pass,
        local_desktop_scopes, start_session, validate_pass,
    };

    const NOW: i64 = 1_798_761_600;

    fn started_registry(token: &str) -> SessionRegistry {
        let (registry, result) = start_session(
            SessionRegistry::default(),
            token.to_string(),
            local_desktop_scopes(),
            NOW,
        );
        result.expect("start session");
        registry
    }

    #[test]
    fn b20_b22_pass_is_bound_to_its_session_and_expires_after_five_minutes() {
        let registry = started_registry("session-one");
        let (registry, result) = issue_pass(registry, "session-one", "pass-one".to_string(), NOW);
        let issued = result.expect("issue pass");
        assert_eq!(issued.expires_at, NOW + PASS_LIFETIME_SECONDS);
        assert!(validate_pass(&registry, "pass-one", NOW).is_some());
        assert!(validate_pass(&registry, "pass-one", NOW + PASS_LIFETIME_SECONDS - 1).is_some());
        assert!(validate_pass(&registry, "pass-one", NOW + PASS_LIFETIME_SECONDS).is_none());
        assert!(validate_pass(&registry, "wrong-pass", NOW).is_none());

        let (replaced, _) = start_session(
            registry,
            "session-two".to_string(),
            local_desktop_scopes(),
            NOW,
        );
        assert!(validate_pass(&replaced, "pass-one", NOW).is_none());
        assert!(authenticate_session(&replaced, "session-one", NOW).is_none());
        assert!(authenticate_session(&replaced, "session-two", NOW).is_some());
    }

    #[test]
    fn b18_b26_b27_full_session_holds_every_scope_and_expires_at_thirty_days() {
        let registry = started_registry("session-one");
        let access = authenticate_session(&registry, "session-one", NOW).expect("session");
        for scope in LOCAL_DESKTOP_SCOPES {
            assert!(access.has_scope(scope));
        }
        assert!(
            authenticate_session(&registry, "session-one", NOW + SESSION_LIFETIME_SECONDS - 1)
                .is_some()
        );
        assert!(
            authenticate_session(&registry, "session-one", NOW + SESSION_LIFETIME_SECONDS)
                .is_none()
        );
    }

    #[test]
    fn owner_hardening_credential_records_redact_debug_text() {
        use super::{PassRecord, SessionRecord};

        let session_secret = "session-secret-debug-check";
        let pass_secret = "pass-secret-debug-check";
        let (registry, result) = start_session(
            SessionRegistry::default(),
            session_secret.to_string(),
            local_desktop_scopes(),
            NOW,
        );
        let grant = result.expect("session grant");
        let (registry, result) = issue_pass(registry, session_secret, pass_secret.to_string(), NOW);
        let issued = result.expect("issued pass");
        let record = SessionRecord {
            token: session_secret.to_string(),
            scopes: local_desktop_scopes(),
            expires_at: NOW,
        };
        let pass = PassRecord {
            pass: pass_secret.to_string(),
            session_token: session_secret.to_string(),
            expires_at: NOW,
        };
        for (label, text) in [
            ("SessionGrant", format!("{grant:?}")),
            ("IssuedPass", format!("{issued:?}")),
            ("SessionRecord", format!("{record:?}")),
            ("PassRecord", format!("{pass:?}")),
            ("SessionRegistry", format!("{registry:?}")),
        ] {
            assert!(
                !text.contains(session_secret) && !text.contains(pass_secret),
                "{label} debug leaked a credential: {text}"
            );
            assert!(
                text.contains("redacted"),
                "{label} debug must mark the credential redacted: {text}"
            );
        }
    }

    #[test]
    fn owner_hardening_pass_limit_refuses_an_extra_live_pass() {
        let mut registry = started_registry("session-limit");
        for index in 0..MAX_LIVE_PASSES_PER_SESSION {
            let (next, result) =
                issue_pass(registry, "session-limit", format!("pass-{index}"), NOW);
            registry = next;
            result.expect("pass within the session limit");
        }
        let (limited, result) =
            issue_pass(registry, "session-limit", "pass-extra".to_string(), NOW);
        assert_eq!(result.err(), Some(SessionError::TooManyPasses));
        assert!(validate_pass(&limited, "pass-extra", NOW).is_none());
        assert!(validate_pass(&limited, "pass-0", NOW).is_some());

        let later = NOW + PASS_LIFETIME_SECONDS;
        let (reopened, result) =
            issue_pass(limited, "session-limit", "pass-late".to_string(), later);
        result.expect("expired passes free slots");
        assert!(validate_pass(&reopened, "pass-late", later).is_some());
    }
}
