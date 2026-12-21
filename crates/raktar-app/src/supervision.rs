use std::time::Duration;

/// First crash backoff delay.
pub const CRASH_BACKOFF_START: Duration = Duration::from_millis(500);
/// Largest crash backoff delay.
pub const CRASH_BACKOFF_MAX: Duration = Duration::from_secs(10);
/// Limit for the readiness report wait.
pub const READINESS_TIMEOUT: Duration = Duration::from_secs(180);
/// Wait before the shell kills a server that ignores the stop request.
pub const STOP_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
/// Failed starts without readiness before the shell reports a startup failure.
pub const FAILED_START_LIMIT: u32 = 3;
const CRASH_BACKOFF_FACTOR: u32 = 2;
/// Server exit code for an owned state home.
pub const EXIT_OWNED_STATE_HOME: i32 = 10;
/// Server exit code for an incompatible database.
pub const EXIT_INCOMPATIBLE_DATABASE: i32 = 11;

/// How the server process ended, as far as the shell can see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildExit {
    Code(i32),
    Killed,
}

impl ChildExit {
    pub fn exit_code(self) -> Option<i32> {
        match self {
            Self::Code(code) => Some(code),
            Self::Killed => None,
        }
    }
}

/// Why the server refused to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalKind {
    OwnedStateHome,
    IncompatibleDatabase,
}

impl RefusalKind {
    pub fn from_exit_code(exit: ChildExit) -> Option<Self> {
        match exit.exit_code() {
            Some(code) if code == EXIT_OWNED_STATE_HOME => Some(Self::OwnedStateHome),
            Some(code) if code == EXIT_INCOMPATIBLE_DATABASE => Some(Self::IncompatibleDatabase),
            _ => None,
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            Self::OwnedStateHome => "owned-state-home",
            Self::IncompatibleDatabase => "incompatible-database",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::OwnedStateHome => "another live server owns the state home",
            Self::IncompatibleDatabase => "the state database is not compatible",
        }
    }
}

/// Why the shell reported a startup failure without a server refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupFailureKind {
    ReadinessTimeout,
    RepeatedEarlyExit,
}

impl StartupFailureKind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::ReadinessTimeout => "readiness-timeout",
            Self::RepeatedEarlyExit => "repeated-early-exit",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::ReadinessTimeout => "the local server did not report ready in time",
            Self::RepeatedEarlyExit => "the local server stopped before it reported ready",
        }
    }
}

/// One pure instruction from the supervision state machine to the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisionEffect {
    LaunchServer,
    ReportStartupFailure(StartupFailureKind),
    ReportStartupRefusal(RefusalKind),
    StopServer { timeout: Duration },
}

/// One event that the shell feeds into the supervision state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisionEvent {
    Start,
    ReadinessReported,
    MigrationProgress,
    ChildExited(ChildExit),
    Tick,
    Quit,
}

/// The states of the desktop shell supervision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisionState {
    Idle,
    Launching {
        started_at: Duration,
        readiness_deadline: Duration,
        timeout_reported: bool,
    },
    Running,
    RestartWaiting {
        retry_at: Duration,
        delay: Duration,
    },
    Refused {
        kind: RefusalKind,
    },
}

/// Pure supervision state with time fed in by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Supervision {
    state: SupervisionState,
    failed_starts: u32,
    failure_reported: bool,
    next_backoff: Duration,
}

/// New supervision values and the effects to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupervisionOutcome {
    pub supervision: Supervision,
    pub effects: Vec<SupervisionEffect>,
}

/// Whether the shell keeps waiting for exit or kills the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownDecision {
    KeepWaiting,
    Kill,
}

impl Supervision {
    pub fn idle() -> Self {
        Self {
            state: SupervisionState::Idle,
            failed_starts: 0,
            failure_reported: false,
            next_backoff: CRASH_BACKOFF_START,
        }
    }

    pub fn state(&self) -> &SupervisionState {
        &self.state
    }

    pub fn failed_starts(&self) -> u32 {
        self.failed_starts
    }

    pub fn next_backoff(&self) -> Duration {
        self.next_backoff
    }

    pub fn apply(self, now: Duration, event: SupervisionEvent) -> SupervisionOutcome {
        match event {
            SupervisionEvent::Start => self.on_start(now),
            SupervisionEvent::ReadinessReported => self.on_readiness(),
            SupervisionEvent::MigrationProgress => self.on_migration_progress(now),
            SupervisionEvent::ChildExited(exit) => self.on_child_exit(now, exit),
            SupervisionEvent::Tick => self.on_tick(now),
            SupervisionEvent::Quit => self.on_quit(),
        }
    }

    fn on_start(self, now: Duration) -> SupervisionOutcome {
        if self.state != SupervisionState::Idle {
            return unchanged(self);
        }
        let reset = self.reset_streak();
        let state = SupervisionState::Launching {
            started_at: now,
            readiness_deadline: now + READINESS_TIMEOUT,
            timeout_reported: false,
        };
        SupervisionOutcome {
            supervision: Supervision { state, ..reset },
            effects: vec![SupervisionEffect::LaunchServer],
        }
    }

    fn on_readiness(self) -> SupervisionOutcome {
        if !matches!(self.state, SupervisionState::Launching { .. }) {
            return unchanged(self);
        }
        let reset = self.reset_streak();
        SupervisionOutcome {
            supervision: Supervision {
                state: SupervisionState::Running,
                ..reset
            },
            effects: Vec::new(),
        }
    }

    fn on_migration_progress(self, now: Duration) -> SupervisionOutcome {
        let SupervisionState::Launching {
            started_at,
            timeout_reported,
            ..
        } = self.state
        else {
            return unchanged(self);
        };
        let state = SupervisionState::Launching {
            started_at,
            readiness_deadline: now + READINESS_TIMEOUT,
            timeout_reported,
        };
        SupervisionOutcome {
            supervision: Supervision { state, ..self },
            effects: Vec::new(),
        }
    }

    fn on_child_exit(self, now: Duration, exit: ChildExit) -> SupervisionOutcome {
        match self.state {
            SupervisionState::Launching { .. } => self.on_launching_exit(now, exit),
            SupervisionState::Running => self.on_running_exit(now),
            _ => unchanged(self),
        }
    }

    fn on_launching_exit(self, now: Duration, exit: ChildExit) -> SupervisionOutcome {
        if let Some(kind) = RefusalKind::from_exit_code(exit) {
            let state = SupervisionState::Refused { kind };
            return SupervisionOutcome {
                supervision: Supervision { state, ..self },
                effects: vec![SupervisionEffect::ReportStartupRefusal(kind)],
            };
        }
        let failed_starts = self.failed_starts.saturating_add(1);
        let delay = self.next_backoff;
        let next_backoff = doubled_backoff(delay);
        let mut effects = Vec::new();
        let mut failure_reported = self.failure_reported;
        if failed_starts >= FAILED_START_LIMIT && !failure_reported {
            effects.push(SupervisionEffect::ReportStartupFailure(
                StartupFailureKind::RepeatedEarlyExit,
            ));
            failure_reported = true;
        }
        let state = SupervisionState::RestartWaiting {
            retry_at: now + delay,
            delay,
        };
        let supervision = Supervision {
            state,
            failed_starts,
            failure_reported,
            next_backoff,
        };
        SupervisionOutcome {
            supervision,
            effects,
        }
    }

    fn on_running_exit(self, now: Duration) -> SupervisionOutcome {
        let delay = self.next_backoff;
        let next_backoff = doubled_backoff(delay);
        let state = SupervisionState::RestartWaiting {
            retry_at: now + delay,
            delay,
        };
        SupervisionOutcome {
            supervision: Supervision {
                state,
                next_backoff,
                ..self
            },
            effects: Vec::new(),
        }
    }

    fn on_tick(self, now: Duration) -> SupervisionOutcome {
        match self.state {
            SupervisionState::Launching {
                started_at,
                readiness_deadline,
                timeout_reported: false,
            } if now >= readiness_deadline => {
                let state = SupervisionState::Launching {
                    started_at,
                    readiness_deadline,
                    timeout_reported: true,
                };
                SupervisionOutcome {
                    supervision: Supervision { state, ..self },
                    effects: vec![SupervisionEffect::ReportStartupFailure(
                        StartupFailureKind::ReadinessTimeout,
                    )],
                }
            }
            SupervisionState::RestartWaiting { retry_at, .. } if now >= retry_at => {
                let state = SupervisionState::Launching {
                    started_at: now,
                    readiness_deadline: now + READINESS_TIMEOUT,
                    timeout_reported: false,
                };
                SupervisionOutcome {
                    supervision: Supervision { state, ..self },
                    effects: vec![SupervisionEffect::LaunchServer],
                }
            }
            _ => unchanged(self),
        }
    }

    fn on_quit(self) -> SupervisionOutcome {
        let needs_stop = matches!(
            self.state,
            SupervisionState::Launching { .. } | SupervisionState::Running
        );
        let effects = if needs_stop {
            vec![SupervisionEffect::StopServer {
                timeout: STOP_WAIT_TIMEOUT,
            }]
        } else {
            Vec::new()
        };
        SupervisionOutcome {
            supervision: Self::idle(),
            effects,
        }
    }

    fn reset_streak(self) -> Self {
        Self {
            failed_starts: 0,
            failure_reported: false,
            next_backoff: CRASH_BACKOFF_START,
            ..self
        }
    }
}

/// Decide whether a stopped server has used up its wait before the kill.
pub fn shutdown_decision(stop_requested_at: Duration, now: Duration) -> ShutdownDecision {
    if now.saturating_sub(stop_requested_at) >= STOP_WAIT_TIMEOUT {
        ShutdownDecision::Kill
    } else {
        ShutdownDecision::KeepWaiting
    }
}

fn doubled_backoff(current: Duration) -> Duration {
    let doubled = current.saturating_mul(CRASH_BACKOFF_FACTOR);
    if doubled > CRASH_BACKOFF_MAX {
        CRASH_BACKOFF_MAX
    } else {
        doubled
    }
}

fn unchanged(supervision: Supervision) -> SupervisionOutcome {
    SupervisionOutcome {
        supervision,
        effects: Vec::new(),
    }
}
