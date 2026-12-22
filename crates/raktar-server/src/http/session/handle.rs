//! Session handle, socket binding registry and socket access value.

use super::{
    IssuedPass, SessionAccess, SessionError, SessionGrant, SessionRegistry, authenticate_session,
    expired_active_generation, issue_pass, start_session, validate_pass,
};

struct SocketBindingEntry {
    id: u64,
    generation: u64,
    close: tokio::sync::oneshot::Sender<()>,
}

#[derive(Default)]
struct SocketBindings {
    next_id: u64,
    entries: Vec<SocketBindingEntry>,
    live_count: usize,
}

/// Session binding of one open socket channel.
pub struct SocketAccess {
    pub(in crate::http) id: u64,
    pub(in crate::http) generation: u64,
    pub(in crate::http) access: SessionAccess,
    pub(in crate::http) close: tokio::sync::oneshot::Receiver<()>,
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
            bindings.live_count = bindings.live_count.saturating_add(1);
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
        bindings.live_count = bindings.live_count.saturating_sub(1);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn live_binding_count(&self) -> usize {
        self.bindings.lock().await.live_count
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
            active: Some(super::SessionRecord {
                token,
                scopes,
                expires_at,
            }),
            passes: Vec::new(),
            generation,
        };
    }
}
