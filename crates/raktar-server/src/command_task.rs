use raktar_core::{
    Command as CoreCommand, CoreError, Decision, DecisionState, Reply, SetDisplayName, apply,
    decide, rebuild,
};
use raktar_messages::{
    Event, FromValue, MessageError, ReadModelChange as MessageReadModelChange, VALUE_VERSION,
    Value, from_text, read, record_field, to_text, variant_payload, write,
};
use raktar_store::{
    CommandStatus as StoreCommandStatus, CommitRequest, CommitResult, ErrorKind as StoreErrorKind,
    EventFilter, NewEvent, ReadModelChange as StoreReadModelChange, Store, StoreError, StoredEvent,
    TargetKind,
};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::logging::COMPONENT;
use crate::store_task::{StoreHandle, StoreTaskError};
use crate::timestamp::{ClockError, ServerTime, now};

pub const COMMAND_INBOX_CAPACITY: usize = 64;
pub const LIVE_SUBSCRIBER_CAPACITY: usize = 256;
const ENVIRONMENT_TARGET_KIND: TargetKind = TargetKind::Project;
const ENVIRONMENT_STREAM_PREFIX: &str = "environment:";
const SET_DISPLAY_NAME_COMMAND_NAME: &str = "environment.set_display_name";
const DISPLAY_NAME_FIELD: &str = "display_name";
const DISPLAY_NAME_SET_REPLY_TAG: &str = "display_name_set";
const DISPLAY_NAME_TOO_LONG_TAG: &str = "display-name-too-long";
const DISPLAY_NAME_TOO_LONG_MESSAGE: &str = "display name is too long";
const CORE_REJECTION_TAG: &str = "core-rejection";
const DEFAULT_REJECTION_TAG: &str = "command-rejected";
const DEFAULT_REJECTION_MESSAGE: &str = "command failed a core check";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandPayload {
    SetDisplayName { display_name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRequest {
    pub command_id: String,
    pub target_kind: TargetKind,
    pub target: String,
    pub payload: CommandPayload,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub tag: String,
    pub message: String,
}

impl Rejection {
    fn new(tag: &str, message: &str) -> Self {
        Self {
            tag: tag.to_string(),
            message: message.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandOutcome {
    Accepted { reply: Reply, cursor: i64 },
    Rejected { rejection: Rejection, cursor: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandReply {
    pub outcome: CommandOutcome,
    pub repeat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveEvent {
    pub sequence: i64,
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandError {
    Conflict,
    Clock(ClockError),
    Encode(MessageError),
    Decode(MessageError),
    MissingStoredReply,
    Store(StoreTaskError),
    NumberRange,
    TaskClosed,
}

impl CommandError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Conflict => "conflict",
            Self::Clock(error) => error.tag(),
            Self::Encode(_) => "message-encode-failed",
            Self::Decode(_) => "message-decode-failed",
            Self::MissingStoredReply => "stored-reply-missing",
            Self::Store(error) => error.tag(),
            Self::NumberRange => "value-out-of-range",
            Self::TaskClosed => "command-task-closed",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Conflict => "command id belongs to another target",
            Self::Clock(error) => error.message(),
            Self::Encode(_) => "could not encode a core message",
            Self::Decode(_) => "could not decode a stored core message",
            Self::MissingStoredReply => "stored command reply is missing",
            Self::Store(error) => error.message(),
            Self::NumberRange => "a numeric value is out of range",
            Self::TaskClosed => "command task is closed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandSystemError {
    Store(StoreError),
    Replay(CoreError),
}

impl CommandSystemError {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Store(_) => "database-read-failed",
            Self::Replay(_) => "state-replay-failed",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Store(_) => "could not read stored events",
            Self::Replay(_) => "stored events could not be replayed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandTaskError {
    StateApply {
        command_id: String,
        error: CoreError,
    },
}

impl CommandTaskError {
    pub fn tag(&self) -> &'static str {
        "state-apply-failed"
    }

    pub fn message(&self) -> &'static str {
        "committed event could not be applied to decision state"
    }

    pub fn command_id(&self) -> &str {
        match self {
            Self::StateApply { command_id, .. } => command_id,
        }
    }

    pub fn core_error_kind(&self) -> &'static str {
        match self {
            Self::StateApply { error, .. } => match error {
                CoreError::DisplayNameTooLong { .. } => "display-name-too-long",
                CoreError::StreamPositionOverflow => "stream-position-overflow",
                CoreError::UnknownEventType(_) => "unknown-event-type",
                CoreError::Message(_) => "message-error",
            },
        }
    }
}

#[derive(Clone)]
struct EnvironmentTarget {
    kind: TargetKind,
    id: String,
}

#[derive(Clone)]
pub struct CommandHandle {
    inbox: mpsc::Sender<CommandMessage>,
    live: broadcast::Sender<LiveEvent>,
    environment_target: EnvironmentTarget,
}

enum CommandMessage {
    Submit {
        request: CommandRequest,
        reply: oneshot::Sender<Result<CommandReply, CommandError>>,
    },
    DecisionState {
        reply: oneshot::Sender<DecisionState>,
    },
}

struct CommandContext {
    store: StoreHandle,
    live: broadcast::Sender<LiveEvent>,
}

pub struct CommandSystem {
    commands: CommandHandle,
    shutdown: Option<oneshot::Sender<()>>,
    command_join: Option<JoinHandle<Result<(), CommandTaskError>>>,
    store_join: Option<JoinHandle<()>>,
}

impl CommandSystem {
    pub fn start(store: Store, environment_identity: String) -> Result<Self, CommandSystemError> {
        let state = rebuild_decision_state(&store)?;
        let (store_handle, store_join) = StoreHandle::spawn(store);
        let (live, _) = broadcast::channel(LIVE_SUBSCRIBER_CAPACITY);
        let (inbox_tx, inbox_rx) = mpsc::channel(COMMAND_INBOX_CAPACITY);
        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let context = CommandContext {
            store: store_handle,
            live: live.clone(),
        };
        let command_join = tokio::spawn(run_command_task(inbox_rx, context, state, shutdown_rx));
        let environment_target = EnvironmentTarget {
            kind: ENVIRONMENT_TARGET_KIND,
            id: environment_identity,
        };
        let commands = CommandHandle {
            inbox: inbox_tx,
            live,
            environment_target,
        };
        Ok(Self {
            commands,
            shutdown: Some(shutdown_tx),
            command_join: Some(command_join),
            store_join: Some(store_join),
        })
    }

    pub fn handle(&self) -> CommandHandle {
        self.commands.clone()
    }

    pub async fn shutdown(&mut self) {
        if let Some(sender) = self.shutdown.take()
            && sender.send(()).is_err()
        {
            // The command task may already have stopped before shutdown.
            tracing::debug!(
                component = COMPONENT,
                event = "shutdown_channel_closed",
                message = "command task already stopped"
            );
        }
        if let Some(join) = self.command_join.take() {
            match join.await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    // The command task logged this failure when it stopped.
                    tracing::debug!(
                        component = COMPONENT,
                        event = "command_task_join_error",
                        error_tag = error.tag(),
                        command_id = error.command_id(),
                        message = error.message()
                    );
                }
                Err(_) => {
                    tracing::warn!(
                        component = COMPONENT,
                        event = "command_task_join_failed",
                        message = "command task did not exit cleanly"
                    );
                }
            }
        }
        if let Some(join) = self.store_join.take() {
            match join.await {
                Ok(()) => {}
                Err(_) => {
                    tracing::warn!(
                        component = COMPONENT,
                        event = "store_task_join_failed",
                        message = "store task did not exit cleanly"
                    );
                }
            }
        }
    }
}

impl CommandHandle {
    pub async fn set_display_name(
        &self,
        command_id: &str,
        display_name: &str,
    ) -> Result<CommandReply, CommandError> {
        self.submit(CommandRequest {
            command_id: command_id.to_string(),
            target_kind: self.environment_target.kind,
            target: self.environment_target.id.clone(),
            payload: CommandPayload::SetDisplayName {
                display_name: display_name.to_string(),
            },
        })
        .await
    }

    pub async fn submit(&self, request: CommandRequest) -> Result<CommandReply, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::Submit { request, reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)?
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.live.subscribe()
    }

    pub async fn decision_state(&self) -> Result<DecisionState, CommandError> {
        let (reply, reply_rx) = oneshot::channel();
        self.inbox
            .send(CommandMessage::DecisionState { reply })
            .await
            .map_err(|_| CommandError::TaskClosed)?;
        reply_rx.await.map_err(|_| CommandError::TaskClosed)
    }
}

fn rebuild_decision_state(store: &Store) -> Result<DecisionState, CommandSystemError> {
    let stored_events = store
        .read_events(&EventFilter::default())
        .map_err(CommandSystemError::Store)?;
    let event_texts: Vec<String> = stored_events
        .into_iter()
        .map(|event| event.payload)
        .collect();
    rebuild(&event_texts).map_err(CommandSystemError::Replay)
}

async fn run_command_task(
    mut inbox: mpsc::Receiver<CommandMessage>,
    context: CommandContext,
    state: DecisionState,
    shutdown: oneshot::Receiver<()>,
) -> Result<(), CommandTaskError> {
    let mut state = state;
    let mut shutdown = Box::pin(shutdown);
    loop {
        tokio::select! {
            result = &mut shutdown => {
                if result.is_err() {
                    // A dropped shutdown sender stops the task the same way.
                    tracing::debug!(
                        component = COMPONENT,
                        event = "shutdown_sender_dropped",
                        message = "shutdown sender dropped"
                    );
                }
                return Ok(());
            }
            message = inbox.recv() => {
                let Some(message) = message else { return Ok(()); };
                match process_message(state, &context, message).await {
                    Ok(next_state) => state = next_state,
                    Err(error) => {
                        tracing::error!(
                            component = COMPONENT,
                            event = "command_task_failed",
                            error_tag = error.tag(),
                            command_id = error.command_id(),
                            core_error_kind = error.core_error_kind(),
                            message = error.message()
                        );
                        return Err(error);
                    }
                }
            }
        }
    }
}

async fn process_message(
    state: DecisionState,
    context: &CommandContext,
    message: CommandMessage,
) -> Result<DecisionState, CommandTaskError> {
    match message {
        CommandMessage::Submit { request, reply } => {
            let (next_state, result) = handle_submit(state, context, request).await?;
            if reply.send(result).is_err() {
                // The requester may have dropped its reply channel before the reply.
                tracing::debug!(
                    component = COMPONENT,
                    event = "command_reply_dropped",
                    message = "reply receiver dropped"
                );
            }
            Ok(next_state)
        }
        CommandMessage::DecisionState { reply } => {
            let snapshot = state.clone();
            if reply.send(snapshot).is_err() {
                // The requester may have dropped its reply channel before the snapshot.
                tracing::debug!(
                    component = COMPONENT,
                    event = "state_reply_dropped",
                    message = "reply receiver dropped"
                );
            }
            Ok(state)
        }
    }
}

async fn handle_submit(
    state: DecisionState,
    context: &CommandContext,
    request: CommandRequest,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let time = match now() {
        Ok(time) => time,
        Err(error) => return Ok((state, Err(CommandError::Clock(error)))),
    };
    match decide_command(&state, &request, &time) {
        Ok(decision) => commit_decision(state, context, &request, decision, &time).await,
        Err(error) => {
            let rejection = rejection_for_core(&error);
            let result =
                submit_rejection(state, context, &request, rejection, time.unix_seconds).await;
            Ok(result)
        }
    }
}

fn decide_command(
    state: &DecisionState,
    request: &CommandRequest,
    time: &ServerTime,
) -> Result<Decision, CoreError> {
    decide(state, &build_core_command(request, time))
}

fn build_core_command(request: &CommandRequest, time: &ServerTime) -> CoreCommand {
    match &request.payload {
        CommandPayload::SetDisplayName { display_name } => {
            CoreCommand::SetDisplayName(SetDisplayName {
                command_id: request.command_id.clone(),
                event_id: Uuid::new_v4().to_string(),
                stream: environment_stream(&request.target),
                occurred_at: time.timestamp.clone(),
                display_name: display_name.clone(),
            })
        }
    }
}

fn environment_stream(target: &str) -> String {
    format!("{ENVIRONMENT_STREAM_PREFIX}{target}")
}

async fn commit_decision(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    decision: Decision,
    time: &ServerTime,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let commit = match build_accepted_commit(request, &decision, time.unix_seconds) {
        Ok(commit) => commit,
        Err(error) => return Ok((state, Err(error))),
    };
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return Ok((state, Err(map_store_error(error)))),
    };
    if result.repeat {
        return Ok((state, finish_repeat(&result)));
    }
    finish_new_commit(state, context, request, decision, result)
}

fn map_store_error(error: StoreTaskError) -> CommandError {
    match error {
        StoreTaskError::Store(store_error) if store_error.kind() == StoreErrorKind::Conflict => {
            CommandError::Conflict
        }
        other => CommandError::Store(other),
    }
}

fn finish_repeat(result: &CommitResult) -> Result<CommandReply, CommandError> {
    let cursor = result.result_sequence;
    match result.command_record.status {
        StoreCommandStatus::Accepted => {
            let Some(text) = result.command_record.reply_text.as_deref() else {
                return Err(CommandError::MissingStoredReply);
            };
            let reply = decode_reply(text)?;
            Ok(CommandReply {
                outcome: CommandOutcome::Accepted { reply, cursor },
                repeat: true,
            })
        }
        StoreCommandStatus::Rejected => {
            let tag = result
                .command_record
                .error
                .as_deref()
                .unwrap_or(DEFAULT_REJECTION_TAG);
            let rejection = rejection_from_stored(tag);
            Ok(CommandReply {
                outcome: CommandOutcome::Rejected { rejection, cursor },
                repeat: true,
            })
        }
    }
}

fn finish_new_commit(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    decision: Decision,
    result: CommitResult,
) -> Result<(DecisionState, Result<CommandReply, CommandError>), CommandTaskError> {
    let next_state = match apply_events(state, &decision.events) {
        Ok(next) => next,
        Err(error) => {
            // Decision state and the store now disagree, so the command task must stop.
            return Err(CommandTaskError::StateApply {
                command_id: request.command_id.clone(),
                error,
            });
        }
    };
    let live_events = match live_events_for(
        request.target_kind,
        result.result_sequence,
        &result.events,
        &decision.events,
    ) {
        Ok(events) => events,
        Err(error) => return Ok((next_state, Err(error))),
    };
    for live_event in live_events {
        if context.live.send(live_event).is_err() {
            // No live subscriber is connected, so a failed send is expected.
            tracing::debug!(
                component = COMPONENT,
                event = "live_event_dropped",
                message = "no live subscriber received the committed event"
            );
        }
    }
    let reply = CommandReply {
        outcome: CommandOutcome::Accepted {
            reply: decision.reply,
            cursor: result.result_sequence,
        },
        repeat: false,
    };
    Ok((next_state, Ok(reply)))
}

fn apply_events(state: DecisionState, events: &[Event]) -> Result<DecisionState, CoreError> {
    let mut current = state;
    for event in events {
        current = apply(current, event)?;
    }
    Ok(current)
}

async fn submit_rejection(
    state: DecisionState,
    context: &CommandContext,
    request: &CommandRequest,
    rejection: Rejection,
    occurred_at: i64,
) -> (DecisionState, Result<CommandReply, CommandError>) {
    let commit = build_rejected_commit(request, &rejection, occurred_at);
    let result = match context.store.commit(commit).await {
        Ok(result) => result,
        Err(error) => return (state, Err(map_store_error(error))),
    };
    if result.repeat {
        return (state, finish_repeat(&result));
    }
    let reply = CommandReply {
        outcome: CommandOutcome::Rejected {
            rejection,
            cursor: result.result_sequence,
        },
        repeat: false,
    };
    (state, Ok(reply))
}

fn build_accepted_commit(
    request: &CommandRequest,
    decision: &Decision,
    occurred_at: i64,
) -> Result<CommitRequest, CommandError> {
    let mut events = Vec::with_capacity(decision.events.len());
    for event in &decision.events {
        events.push(encode_event(event, occurred_at)?);
    }
    Ok(CommitRequest {
        command_id: request.command_id.clone(),
        target_kind: request.target_kind,
        target: request.target.clone(),
        target_stream: environment_stream(&request.target),
        command_name: SET_DISPLAY_NAME_COMMAND_NAME.to_string(),
        accepted_at: occurred_at,
        status: StoreCommandStatus::Accepted,
        error: None,
        reply_text: Some(encode_reply(&decision.reply)?),
        events,
        read_model_changes: decision
            .read_model_changes
            .iter()
            .map(convert_read_model_change)
            .collect(),
    })
}

fn build_rejected_commit(
    request: &CommandRequest,
    rejection: &Rejection,
    occurred_at: i64,
) -> CommitRequest {
    CommitRequest {
        command_id: request.command_id.clone(),
        target_kind: request.target_kind,
        target: request.target.clone(),
        target_stream: environment_stream(&request.target),
        command_name: SET_DISPLAY_NAME_COMMAND_NAME.to_string(),
        accepted_at: occurred_at,
        status: StoreCommandStatus::Rejected,
        error: Some(rejection.tag.clone()),
        reply_text: None,
        events: Vec::new(),
        read_model_changes: Vec::new(),
    }
}

fn encode_event(event: &Event, occurred_at: i64) -> Result<NewEvent, CommandError> {
    let payload =
        to_text(event).map_err(|error| CommandError::Encode(MessageError::Write(error)))?;
    let stream_position =
        i64::try_from(event.stream_position).map_err(|_| CommandError::NumberRange)?;
    let schema_version = i64::try_from(VALUE_VERSION).map_err(|_| CommandError::NumberRange)?;
    Ok(NewEvent {
        event_id: event.event_id.clone(),
        stream: event.stream.clone(),
        stream_position,
        event_type: event.event_type.clone(),
        occurred_at,
        run_id: event.run_id.clone(),
        node_id: event.node_id.clone(),
        payload,
        schema_version,
    })
}

fn convert_read_model_change(change: &MessageReadModelChange) -> StoreReadModelChange {
    match change {
        MessageReadModelChange::Put {
            kind,
            key,
            record_text,
        } => StoreReadModelChange::Put {
            kind: kind.clone(),
            key: key.clone(),
            record_text: record_text.clone(),
        },
        MessageReadModelChange::Delete { kind, key } => StoreReadModelChange::Delete {
            kind: kind.clone(),
            key: key.clone(),
        },
    }
}

fn encode_reply(reply: &Reply) -> Result<String, CommandError> {
    let value = match reply {
        Reply::DisplayNameSet { display_name } => Value::Variant {
            tag: DISPLAY_NAME_SET_REPLY_TAG.to_string(),
            value: Box::new(Value::Record(vec![(
                DISPLAY_NAME_FIELD.to_string(),
                Value::Text(display_name.clone()),
            )])),
        },
    };
    write(&value, VALUE_VERSION).map_err(|error| CommandError::Encode(MessageError::Write(error)))
}

fn decode_reply(text: &str) -> Result<Reply, CommandError> {
    let decoded = read(text).map_err(|error| CommandError::Decode(MessageError::Read(error)))?;
    if decoded.value_version != VALUE_VERSION {
        return Err(CommandError::Decode(
            MessageError::UnsupportedValueVersion {
                found: decoded.value_version,
                expected: VALUE_VERSION,
            },
        ));
    }
    let payload = variant_payload(&decoded.value, DISPLAY_NAME_SET_REPLY_TAG)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let field = record_field(payload, DISPLAY_NAME_FIELD)
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    let display_name = String::from_value(field.clone())
        .map_err(|error| CommandError::Decode(MessageError::Value(error)))?;
    Ok(Reply::DisplayNameSet { display_name })
}

fn live_events_for(
    target_kind: TargetKind,
    result_sequence: i64,
    stored_events: &[StoredEvent],
    decision_events: &[Event],
) -> Result<Vec<LiveEvent>, CommandError> {
    if target_kind == TargetKind::Thread && !stored_events.is_empty() {
        return decode_stored_events(stored_events);
    }
    assign_sequences(decision_events, result_sequence)
}

fn decode_stored_events(stored_events: &[StoredEvent]) -> Result<Vec<LiveEvent>, CommandError> {
    let mut live = Vec::with_capacity(stored_events.len());
    for stored in stored_events {
        let mut event: Event = from_text(&stored.payload).map_err(CommandError::Decode)?;
        event.event_sequence = u64::try_from(stored.seq).map_err(|_| CommandError::NumberRange)?;
        live.push(LiveEvent {
            sequence: stored.seq,
            event,
        });
    }
    Ok(live)
}

fn assign_sequences(
    events: &[Event],
    result_sequence: i64,
) -> Result<Vec<LiveEvent>, CommandError> {
    if events.is_empty() {
        return Ok(Vec::new());
    }
    let count = i64::try_from(events.len()).map_err(|_| CommandError::NumberRange)?;
    let first = result_sequence
        .checked_sub(count - 1)
        .ok_or(CommandError::NumberRange)?;
    let mut live = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let offset = i64::try_from(index).map_err(|_| CommandError::NumberRange)?;
        let sequence = first.checked_add(offset).ok_or(CommandError::NumberRange)?;
        let mut event = event.clone();
        event.event_sequence = u64::try_from(sequence).map_err(|_| CommandError::NumberRange)?;
        live.push(LiveEvent { sequence, event });
    }
    Ok(live)
}

fn rejection_for_core(error: &CoreError) -> Rejection {
    let (tag, message) = match error {
        CoreError::DisplayNameTooLong { .. } => {
            (DISPLAY_NAME_TOO_LONG_TAG, DISPLAY_NAME_TOO_LONG_MESSAGE)
        }
        _ => (CORE_REJECTION_TAG, DEFAULT_REJECTION_MESSAGE),
    };
    Rejection::new(tag, message)
}

fn rejection_from_stored(tag: &str) -> Rejection {
    match tag {
        DISPLAY_NAME_TOO_LONG_TAG => Rejection::new(tag, DISPLAY_NAME_TOO_LONG_MESSAGE),
        other => Rejection::new(other, DEFAULT_REJECTION_MESSAGE),
    }
}
