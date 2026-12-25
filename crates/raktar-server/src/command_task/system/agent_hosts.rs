use raktar_host::HostForceHandle;

use super::CommandSystem;

impl CommandSystem {
    pub(crate) fn agent_hosts(&self) -> Vec<HostForceHandle> {
        let workers = self
            .provider_workers
            .as_ref()
            .and_then(|s| s.force_handle());
        let check = self.ready_check.as_ref().and_then(|s| s.force_handle());
        workers.into_iter().chain(check).collect()
    }

    pub(crate) fn begin_agent_host_shutdown(&self) {
        if let Some(workers) = self.provider_workers.as_ref() {
            workers.begin_host_shutdown();
        }
        if let Some(check) = self.ready_check.as_ref() {
            check.begin_host_shutdown();
        }
    }
}
