use std::sync::{Arc, Mutex, OnceLock};

use raktar_host::{
    EnvironmentVariable, HostCall, HostConfig, HostForceHandle, HostHandle, HostReply, HostTask,
    ProcessId, StartProcess,
};
use raktar_messages::LocalAgentEnvironmentVariable;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

mod error_output;
mod io;
mod redact;
mod routes;
#[cfg(test)]
mod tests;

use error_output::ErrorOutputCollector;
pub(crate) use error_output::log_agent_start_error_output;
use io::run_writer;
pub(crate) use io::{HostInputWriter, HostOutputReader};
pub(crate) use redact::ScrubConfig;
use routes::{Routes, RoutesInner, StartGuard, begin_shutdown, close_route, route_event};

const PROCESS_START_FAILED_MESSAGE: &str = "process start failed";

#[derive(Clone)]
pub(crate) struct HostLink {
    handle: HostHandle,
    force: HostForceHandle,
    routes: Routes,
}

impl HostLink {
    pub(crate) fn force_handle(&self) -> HostForceHandle {
        self.force.clone()
    }

    pub(crate) fn begin_shutdown(&self) {
        begin_shutdown(&self.routes);
    }
}

pub(crate) struct HostLinkTasks {
    pub(crate) links: HostLink,
    pub(crate) router_join: JoinHandle<()>,
    pub(crate) host_join: JoinHandle<()>,
}

pub(crate) fn spawn_host_link() -> HostLinkTasks {
    let HostTask {
        handle,
        force,
        events,
        join: host_join,
    } = raktar_host::spawn_host(HostConfig::default());
    let routes: Routes = Arc::new(Mutex::new(RoutesInner::default()));
    let router_routes = Arc::clone(&routes);
    let router_join = tokio::spawn(async move {
        let mut events = events;
        while let Some(event) = events.recv().await {
            route_event(&router_routes, event);
        }
    });
    HostLinkTasks {
        links: HostLink {
            handle,
            force,
            routes,
        },
        router_join,
        host_join,
    }
}

pub(crate) struct HostProcess {
    host: HostHandle,
    routes: Routes,
    process_id: ProcessId,
    grace_ms: u64,
    input: Option<HostInputWriter>,
    output: Option<HostOutputReader>,
    exit_code: Arc<OnceLock<Option<i32>>>,
    error_output: Arc<ErrorOutputCollector>,
    route_closed: bool,
    stopped: bool,
}

impl HostProcess {
    /// Start one process and register its event route before an event can be lost.
    #[cfg(test)]
    pub(crate) async fn start(
        links: &HostLink,
        request: StartProcess,
        grace_ms: u64,
    ) -> Result<Self, String> {
        Self::start_with_scrub(links, request, grace_ms, ScrubConfig::default()).await
    }

    /// Start one process with a launch scrub config and register its event route.
    pub(crate) async fn start_with_scrub(
        links: &HostLink,
        request: StartProcess,
        grace_ms: u64,
        scrub: ScrubConfig,
    ) -> Result<Self, String> {
        let (reply, reply_rx) = oneshot::channel();
        let links = links.clone();
        tokio::spawn(async move {
            let result = start_process(&links, request, grace_ms, scrub).await;
            if reply.send(result).is_err() {
                // The caller is gone. The HostProcess drop stops the process.
            }
        });
        match reply_rx.await {
            Ok(result) => result,
            Err(_) => Err(PROCESS_START_FAILED_MESSAGE.to_string()),
        }
    }

    pub(crate) fn disable_error_output(&self) {
        self.error_output.disable();
    }

    pub(crate) fn take_error_output_excerpt(&self) -> Option<String> {
        self.error_output.take_excerpt()
    }

    pub(crate) fn take_io(&mut self) -> Option<(HostInputWriter, HostOutputReader)> {
        let input = self.input.take()?;
        let output = self.output.take()?;
        Some((input, output))
    }

    pub(crate) fn exit_code(&self) -> Option<Option<i32>> {
        self.exit_code.get().copied()
    }

    pub(crate) fn begin_stop(&mut self) {
        if self.route_closed {
            return;
        }
        self.route_closed = true;
        close_route(&self.routes, self.process_id);
    }

    pub(crate) async fn stop(mut self) {
        self.stop_inner().await;
    }

    async fn stop_inner(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.begin_stop();
        self.input = None;
        self.output = None;
        // The process may already be gone, so this stop needs no reply.
        let _ = self
            .host
            .call(HostCall::StopProcess {
                process_id: self.process_id,
                grace_ms: self.grace_ms,
            })
            .await;
    }
}

async fn start_process(
    links: &HostLink,
    request: StartProcess,
    grace_ms: u64,
    scrub: ScrubConfig,
) -> Result<HostProcess, String> {
    let guard = StartGuard::begin(&links.routes);
    match links.handle.call(HostCall::StartProcess(request)).await {
        HostReply::ProcessStarted { process_id } => {
            let (sender, receiver) = mpsc::unbounded_channel();
            guard.register(process_id, sender);
            let (input_tx, input_rx) = mpsc::unbounded_channel();
            tokio::spawn(run_writer(links.handle.clone(), process_id, input_rx));
            let error_output = Arc::new(ErrorOutputCollector::new(scrub));
            let output =
                HostOutputReader::new_with_error_output(receiver, Arc::clone(&error_output));
            let exit_code = output.exit_code_handle();
            Ok(HostProcess {
                host: links.handle.clone(),
                routes: Arc::clone(&links.routes),
                process_id,
                grace_ms,
                input: Some(HostInputWriter::new(input_tx)),
                output: Some(output),
                exit_code,
                error_output,
                route_closed: false,
                stopped: false,
            })
        }
        HostReply::Error { error } => Err(error.message().to_string()),
        _ => Err(PROCESS_START_FAILED_MESSAGE.to_string()),
    }
}

impl Drop for HostProcess {
    fn drop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.begin_stop();
        self.input = None;
        self.output = None;
        let host = self.host.clone();
        let process_id = self.process_id;
        let grace_ms = self.grace_ms;
        tokio::spawn(async move {
            // The dropped process may already be gone. Cleanup is best effort.
            let _ = host
                .call(HostCall::StopProcess {
                    process_id,
                    grace_ms,
                })
                .await;
        });
    }
}

pub(crate) fn environment_variables(
    settings: &[LocalAgentEnvironmentVariable],
) -> Vec<EnvironmentVariable> {
    settings
        .iter()
        .map(|variable| EnvironmentVariable {
            name: variable.name.clone(),
            value: variable.value.clone(),
        })
        .collect()
}
