//! Worker thread for the add step file check and project create call.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crate::add_step_model::{
    FolderProbe, ProjectCreateCall, ProjectCreateRequest, ProjectCreateResult,
};

const WORKER_THREAD_NAME: &str = "add-project-worker";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddStepWorkerEvent {
    Check { revision: u64, missing: bool },
    Create(ProjectCreateResult),
}

enum AddStepWorkerCommand {
    Check {
        revision: u64,
        path: String,
        probe: Arc<dyn FolderProbe>,
    },
    Create {
        request: ProjectCreateRequest,
        call: Arc<dyn ProjectCreateCall>,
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
        self.send(AddStepWorkerCommand::Check {
            revision,
            path,
            probe,
        })
    }

    pub fn create(&self, request: ProjectCreateRequest, call: Arc<dyn ProjectCreateCall>) -> bool {
        self.send(AddStepWorkerCommand::Create { request, call })
    }

    pub fn drain(&self) -> Vec<AddStepWorkerEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.results.try_recv() {
            events.push(event);
        }
        events
    }

    fn send(&self, command: AddStepWorkerCommand) -> bool {
        match self.commands.as_ref() {
            Some(commands) => commands.send(command).is_ok(),
            None => false,
        }
    }
}

impl Default for AddStepWorker {
    fn default() -> Self {
        Self::new()
    }
}

fn run_worker(commands: Receiver<AddStepWorkerCommand>, results: Sender<AddStepWorkerEvent>) {
    while let Ok(command) = commands.recv() {
        match command {
            AddStepWorkerCommand::Check {
                revision,
                path,
                probe,
            } => {
                let missing = !probe.folder_exists(&path);
                // A closed receiver only means the add step view is gone.
                let _ = results.send(AddStepWorkerEvent::Check { revision, missing });
            }
            AddStepWorkerCommand::Create { request, call } => {
                let result = call.create_project(request);
                // A closed receiver only means the add step view is gone.
                let _ = results.send(AddStepWorkerEvent::Create(result));
            }
        }
    }
}
