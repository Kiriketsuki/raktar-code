//! Worker thread for the add step folder check.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::add_step_model::FolderProbe;

const WORKER_THREAD_NAME: &str = "add-project-worker";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddStepWorkerEvent {
    Check { revision: u64, missing: bool },
}

enum AddStepWorkerCommand {
    Check {
        revision: u64,
        path: String,
        probe: Arc<dyn FolderProbe>,
    },
}

pub struct AddStepWorker {
    commands: Option<Sender<AddStepWorkerCommand>>,
    results: Receiver<AddStepWorkerEvent>,
}

impl AddStepWorker {
    pub fn new() -> Self {
        let (command_sender, command_receiver) = mpsc::channel();
        let (result_sender, results) = mpsc::channel();
        let spawned = thread::Builder::new()
            .name(WORKER_THREAD_NAME.to_string())
            .spawn(move || run_worker(command_receiver, result_sender));
        let commands = match spawned {
            Ok(_join) => Some(command_sender),
            Err(_) => None,
        };
        Self { commands, results }
    }

    pub fn check(&self, revision: u64, path: String, probe: Arc<dyn FolderProbe>) -> bool {
        match self.commands.as_ref() {
            Some(commands) => commands
                .send(AddStepWorkerCommand::Check {
                    revision,
                    path,
                    probe,
                })
                .is_ok(),
            None => false,
        }
    }

    pub fn drain(&self) -> Vec<AddStepWorkerEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.results.try_recv() {
            events.push(event);
        }
        events
    }
}

impl Default for AddStepWorker {
    fn default() -> Self {
        Self::new()
    }
}

fn run_worker(commands: Receiver<AddStepWorkerCommand>, results: Sender<AddStepWorkerEvent>) {
    while let Ok(AddStepWorkerCommand::Check {
        revision,
        path,
        probe,
    }) = commands.recv()
    {
        let missing = !probe.folder_exists(&path);
        // A closed receiver only means the add step view is gone.
        let _ = results.send(AddStepWorkerEvent::Check { revision, missing });
    }
}
