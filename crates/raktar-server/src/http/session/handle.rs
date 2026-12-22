//! Session handle, socket binding registry and socket access value.

use std::sync::{Arc, Mutex as StdMutex, MutexGuard};

use super::{
    IssuedPass, SessionAccess, SessionError, SessionGrant, SessionRegistry, authenticate_session,
    expired_active_generation, issue_pass, start_session, validate_pass,
};
use crate::logging::COMPONENT;

struct SocketBindingEntry {
    id: u64,
    generation: u64,
    close: Option<tokio::sync::oneshot::Sender<()>>,
}

#[derive(Default)]
struct SocketBindings {
    next_id: u64,
    entries: Vec<SocketBindingEntry>,
}

/// Releases one socket binding when its socket task or access value ends.
pub(in crate::http) struct SocketBindingGuard {
    bindings: Arc<StdMutex<SocketBindings>>,
    id: u64,
}

impl Drop for SocketBindingGuard {
    fn drop(&mut self) {
        let mut bindings = lock_bindings(&self.bindings);
        bindings.entries.retain(|entry| entry.id != self.id);
    }
}

/// Session binding of one open socket channel.
pub struct SocketAccess {
    pub(in crate::http) generation: u64,
    pub(in crate::http) access: SessionAccess,
    pub(in crate::http) close: tokio::sync::oneshot::Receiver<()>,
    pub(in crate::http) binding: SocketBindingGuard,
}

/// Owner of the in-memory session state.
pub struct SessionHandle {
    registry: tokio::sync::Mutex<SessionRegistry>,
    bindings: Arc<StdMutex<SocketBindings>>,
}

impl SessionHandle {
    pub fn new(registry: SessionRegistry) -> Self {
        Self {
            registry: tokio::sync::Mutex::new(registry),
            bindings: Arc::new(StdMutex::new(SocketBindings::default())),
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
            self.close_bindings_except(generation);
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
            self.close_generation(generation);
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
            self.close_generation(generation);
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
            self.close_generation(generation);
        }
        access
    }

    pub async fn bind_socket(&self, pass: &str, now_seconds: i64) -> Option<SocketAccess> {
        let guard = self.registry.lock().await;
        let Some(access) = validate_pass(&guard, pass, now_seconds) else {
            let expired = expired_active_generation(&guard, now_seconds);
            drop(guard);
            if let Some(generation) = expired {
                self.close_generation(generation);
            }
            return None;
        };
        let generation = guard.generation;
        let (close, close_rx) = tokio::sync::oneshot::channel();
        let id = {
            let mut bindings = lock_bindings(&self.bindings);
            let id = bindings.next_id;
            bindings.next_id = bindings.next_id.wrapping_add(1);
            bindings.entries.push(SocketBindingEntry {
                id,
                generation,
                close: Some(close),
            });
            id
        };
        drop(guard);
        Some(SocketAccess {
            generation,
            access,
            close: close_rx,
            binding: SocketBindingGuard {
                bindings: Arc::clone(&self.bindings),
                id,
            },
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
            self.close_generation(generation);
        }
        valid
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn live_binding_count(&self) -> usize {
        lock_bindings(&self.bindings).entries.len()
    }

    fn close_generation(&self, generation: u64) {
        self.close_bindings(|entry_generation| entry_generation == generation);
    }

    fn close_bindings_except(&self, kept_generation: u64) {
        self.close_bindings(|entry_generation| entry_generation != kept_generation);
    }

    fn close_bindings<F>(&self, should_close: F)
    where
        F: Fn(u64) -> bool,
    {
        let mut bindings = lock_bindings(&self.bindings);
        for entry in bindings.entries.iter_mut() {
            if !should_close(entry.generation) {
                continue;
            }
            if let Some(close) = entry.close.take()
                && close.send(()).is_err()
            {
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

fn lock_bindings(bindings: &StdMutex<SocketBindings>) -> MutexGuard<'_, SocketBindings> {
    match bindings.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            tracing::error!(
                component = COMPONENT,
                event = "socket_bindings_lock_poisoned",
                error_tag = "state-lock-poisoned",
                message = "socket bindings lock is poisoned"
            );
            poisoned.into_inner()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SessionHandle;
    use crate::http::session::{SessionRegistry, local_desktop_scopes};

    const NOW: i64 = 1_798_761_600;

    #[tokio::test]
    async fn a2_dropping_access_without_run_releases_the_binding() {
        let handle = SessionHandle::new(SessionRegistry::default());
        handle
            .start_session("session-token".to_string(), local_desktop_scopes(), NOW)
            .await
            .expect("start session");
        handle
            .issue_pass("session-token", "pass-token".to_string(), NOW)
            .await
            .expect("issue pass");
        let access = handle.bind_socket("pass-token", NOW).await.expect("bind");
        assert_eq!(handle.live_binding_count().await, 1);
        drop(access);
        assert_eq!(handle.live_binding_count().await, 0);
    }
}
