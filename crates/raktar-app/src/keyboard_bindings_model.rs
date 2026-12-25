//! Pure state machine of the keyboard bindings page of spec 15.

use raktar_client::{BindingReply, BindingRule, ClientError, ClientErrorKind};

use crate::binding_dispatch::{
    effective_binding_rules, is_default_binding_for_action, reset_default_binding, rules_equal,
};
use crate::client_ids::{IdError, new_command_id};
use crate::environment_bindings::{
    KeyboardBindingProblem, KeyboardBindingRule, KeyboardBindings, SLICE_ONE_EDITABLE_ACTIONS,
    parse_chord,
};
use crate::keyboard_bindings_conflict::{BindingConflict, find_binding_conflict};
use crate::keyboard_bindings_recording::{RecordKeyInput, RecordOutcome, process_record_key};
use crate::keyboard_bindings_texts as texts;
use crate::notices::{Notice, NoticeKind};
use crate::shortcuts::Platform;

const DEFAULT_ENVIRONMENT_NAME: &str = "The environment";
const FIRST_ROW_ID: BindingRowId = 0;

pub type BindingRowId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardBindingsEnvironment {
    pub connected: bool,
    pub can_update: bool,
    pub environment_name: String,
    pub platform: Platform,
}

impl Default for KeyboardBindingsEnvironment {
    fn default() -> Self {
        Self {
            connected: false,
            can_update: true,
            environment_name: DEFAULT_ENVIRONMENT_NAME.to_string(),
            platform: Platform::current(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingRow {
    pub id: BindingRowId,
    pub effective_index: usize,
    pub stored: KeyboardBindingRule,
    pub draft_chord: String,
    pub recording: bool,
    pub before_record_chord: Option<String>,
}

impl BindingRow {
    pub fn is_dirty(&self) -> bool {
        match (
            parse_chord(&self.draft_chord),
            parse_chord(&self.stored.chord),
        ) {
            (Some(draft), Some(stored)) => draft != stored,
            _ => self.draft_chord.trim() != self.stored.chord.trim(),
        }
    }

    pub fn is_empty_chord(&self) -> bool {
        self.draft_chord.trim().is_empty()
    }

    pub fn is_default(&self) -> bool {
        is_default_binding_for_action(&self.stored)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingOpKind {
    Save,
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveBindingRequest {
    pub command_id: String,
    pub binding: BindingRule,
    pub replaced_binding: Option<BindingRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetBindingRequest {
    pub command_id: String,
    pub default_binding: BindingRule,
    pub replaced_binding: BindingRule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyboardBindingsAction {
    Save(SaveBindingRequest),
    Reset(ResetBindingRequest),
    Notice(Notice),
    BindingsApplied(KeyboardBindings),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyboardBindingsEvent {
    Open,
    Leave,
    Environment(KeyboardBindingsEnvironment),
    ServerBindings(Option<KeyboardBindings>),
    StartRecording(BindingRowId),
    CancelRecording,
    RecordKey(RecordKeyInput),
    ClearChord(BindingRowId),
    SaveRow(BindingRowId),
    ResetRow(BindingRowId),
    SaveReply {
        command_id: String,
        result: Result<BindingReply, ClientError>,
    },
    ResetReply {
        command_id: String,
        result: Result<BindingReply, ClientError>,
    },
}

struct InFlightOp {
    command_id: String,
    row_id: BindingRowId,
    kind: PendingOpKind,
}

pub struct KeyboardBindingsModel {
    open: bool,
    epoch: u64,
    env: KeyboardBindingsEnvironment,
    effective: Vec<KeyboardBindingRule>,
    rows: Vec<BindingRow>,
    next_row_id: BindingRowId,
    in_flight: Option<InFlightOp>,
}

impl KeyboardBindingsModel {
    pub fn new(bindings: Option<&KeyboardBindings>, env: KeyboardBindingsEnvironment) -> Self {
        let effective = effective_binding_rules(bindings);
        let mut next_row_id = FIRST_ROW_ID;
        let rows = reconcile_row_list(Vec::new(), &effective, None, &mut next_row_id);
        Self {
            open: false,
            epoch: 0,
            env,
            effective,
            rows,
            next_row_id,
            in_flight: None,
        }
    }

    pub fn apply(
        mut self,
        event: KeyboardBindingsEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
    ) -> (Self, Vec<KeyboardBindingsAction>) {
        let mut actions = Vec::new();
        self.apply_event(event, id_source, &mut actions);
        (self, actions)
    }

    pub fn apply_in_place(
        &mut self,
        event: KeyboardBindingsEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
    ) -> Vec<KeyboardBindingsAction> {
        let mut actions = Vec::new();
        self.apply_event(event, id_source, &mut actions);
        actions
    }

    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    pub const fn editable(&self) -> bool {
        self.env.connected && self.env.can_update && self.in_flight.is_none()
    }

    pub fn environment(&self) -> &KeyboardBindingsEnvironment {
        &self.env
    }

    pub fn connection_note(&self) -> Option<String> {
        (!self.env.connected).then(|| texts::not_connected_note(&self.env.environment_name))
    }

    pub fn read_only_note(&self) -> Option<&'static str> {
        (self.env.connected && !self.env.can_update).then_some(texts::READ_ONLY_NOTE)
    }

    pub fn busy_note(&self) -> Option<&'static str> {
        if !self.env.connected || !self.env.can_update {
            return None;
        }
        self.in_flight.as_ref().map(|op| match op.kind {
            PendingOpKind::Save => texts::SAVE_IN_FLIGHT_NOTE,
            PendingOpKind::Reset => texts::RESET_IN_FLIGHT_NOTE,
        })
    }

    pub fn effective(&self) -> &[KeyboardBindingRule] {
        &self.effective
    }

    pub fn rows(&self) -> &[BindingRow] {
        &self.rows
    }

    pub fn row(&self, id: BindingRowId) -> Option<&BindingRow> {
        self.rows.iter().find(|row| row.id == id)
    }

    pub fn is_recording(&self) -> bool {
        self.rows.iter().any(|row| row.recording)
    }

    pub fn recording_row_id(&self) -> Option<BindingRowId> {
        self.rows.iter().find(|row| row.recording).map(|row| row.id)
    }

    pub fn save_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub fn row_save_busy(&self, id: BindingRowId) -> bool {
        self.row_busy(id, PendingOpKind::Save)
    }

    pub fn row_reset_busy(&self, id: BindingRowId) -> bool {
        self.row_busy(id, PendingOpKind::Reset)
    }

    pub fn row_save_label(&self, id: BindingRowId) -> &'static str {
        if self.row_save_busy(id) {
            texts::SAVE_BUSY_LABEL
        } else {
            texts::SAVE_LABEL
        }
    }

    pub fn row_reset_label(&self, id: BindingRowId) -> &'static str {
        if self.row_reset_busy(id) {
            texts::RESET_BUSY_LABEL
        } else {
            texts::RESET_LABEL
        }
    }

    pub fn row_shows_save(&self, row: &BindingRow) -> bool {
        row.is_dirty() && !row.recording
    }

    pub fn row_can_save(&self, row: &BindingRow) -> bool {
        self.editable() && self.row_shows_save(row) && !row.is_empty_chord()
    }

    pub fn row_can_reset(&self, row: &BindingRow) -> bool {
        self.editable() && !row.recording && !row.is_default()
    }

    pub fn row_conflict(&self, row: &BindingRow) -> Option<BindingConflict> {
        find_binding_conflict(
            &self.effective,
            Some(row.effective_index),
            &row.draft_chord,
            row.stored.condition.as_deref(),
            self.env.platform,
        )
    }

    fn row_busy(&self, id: BindingRowId, kind: PendingOpKind) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|op| op.row_id == id && op.kind == kind)
    }

    fn apply_event(
        &mut self,
        event: KeyboardBindingsEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<KeyboardBindingsAction>,
    ) {
        match event {
            KeyboardBindingsEvent::Open => self.open_page(),
            KeyboardBindingsEvent::Leave => self.leave_page(),
            KeyboardBindingsEvent::Environment(env) => self.set_environment(env, actions),
            KeyboardBindingsEvent::ServerBindings(bindings) => {
                self.effective = effective_binding_rules(bindings.as_ref());
                self.reconcile_rows(None);
            }
            KeyboardBindingsEvent::SaveReply { command_id, result } => {
                self.apply_reply(PendingOpKind::Save, &command_id, result, actions);
            }
            KeyboardBindingsEvent::ResetReply { command_id, result } => {
                self.apply_reply(PendingOpKind::Reset, &command_id, result, actions);
            }
            KeyboardBindingsEvent::CancelRecording => self.cancel_all_recording(),
            edit if self.open && self.editable() => {
                self.apply_edit_event(edit, id_source, actions);
            }
            _ => {}
        }
    }

    fn apply_edit_event(
        &mut self,
        event: KeyboardBindingsEvent,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<KeyboardBindingsAction>,
    ) {
        match event {
            KeyboardBindingsEvent::StartRecording(id) => self.start_recording(id),
            KeyboardBindingsEvent::RecordKey(input) => self.record_key(&input),
            KeyboardBindingsEvent::ClearChord(id) => self.clear_chord(id),
            KeyboardBindingsEvent::SaveRow(id) => self.save_row(id, id_source, actions),
            KeyboardBindingsEvent::ResetRow(id) => self.reset_row(id, id_source, actions),
            _ => {}
        }
    }

    fn open_page(&mut self) {
        self.open = true;
        self.epoch = self.epoch.wrapping_add(1);
        if self.in_flight.is_none() {
            self.reset_rows_from_effective();
        } else {
            self.reconcile_rows_preserving_in_flight();
        }
    }

    fn leave_page(&mut self) {
        self.cancel_all_recording();
        if self.in_flight.is_none() {
            self.reset_rows_from_effective();
        } else {
            self.reconcile_rows_preserving_in_flight();
        }
        self.open = false;
        self.epoch = self.epoch.wrapping_add(1);
    }

    fn set_environment(
        &mut self,
        env: KeyboardBindingsEnvironment,
        actions: &mut Vec<KeyboardBindingsAction>,
    ) {
        let was_connected = self.env.connected;
        let was_can_update = self.env.can_update;
        self.env = env;
        if was_connected && !self.env.connected {
            self.cancel_all_recording();
            if let Some(op) = self.in_flight.take() {
                actions.push(unknown_outcome_notice(op.kind));
            }
        }
        if was_can_update && !self.env.can_update {
            self.reset_rows_from_effective();
        }
    }

    fn start_recording(&mut self, id: BindingRowId) {
        if !self.rows.iter().any(|row| row.id == id) {
            return;
        }
        for row in &mut self.rows {
            if row.id != id && row.recording {
                cancel_row_recording(row);
            }
        }
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id)
            && !row.recording
        {
            row.before_record_chord = Some(row.draft_chord.clone());
            row.recording = true;
        }
    }

    fn record_key(&mut self, input: &RecordKeyInput) {
        let platform = self.env.platform;
        let Some(row) = self.rows.iter_mut().find(|row| row.recording) else {
            return;
        };
        match process_record_key(input, platform) {
            RecordOutcome::Ignored => {}
            RecordOutcome::Cancelled => cancel_row_recording(row),
            RecordOutcome::Recorded(chord) => {
                row.recording = false;
                row.before_record_chord = None;
                row.draft_chord = chord;
            }
        }
    }

    fn clear_chord(&mut self, id: BindingRowId) {
        self.cancel_all_recording();
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            row.recording = false;
            row.before_record_chord = None;
            row.draft_chord = String::new();
        }
    }

    fn save_row(
        &mut self,
        id: BindingRowId,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<KeyboardBindingsAction>,
    ) {
        self.cancel_all_recording();
        let Some(row) = self.row(id).filter(|row| self.row_can_save(row)) else {
            return;
        };
        let binding = BindingRule {
            action: row.stored.action.clone(),
            chord: row.draft_chord.trim().to_string(),
            condition: row.stored.condition.clone(),
        };
        let replaced_binding = Some(to_wire_rule(&row.stored));
        if let Some(command_id) = self.begin_op(id, PendingOpKind::Save, id_source, actions) {
            actions.push(KeyboardBindingsAction::Save(SaveBindingRequest {
                command_id,
                binding,
                replaced_binding,
            }));
        }
    }

    fn reset_row(
        &mut self,
        id: BindingRowId,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<KeyboardBindingsAction>,
    ) {
        self.cancel_all_recording();
        let Some(row) = self.row(id).filter(|row| self.row_can_reset(row)) else {
            return;
        };
        let Some(default_rule) = reset_default_binding(&row.stored.action, &self.effective) else {
            return;
        };
        let default_binding = to_wire_rule(&default_rule);
        let replaced_binding = to_wire_rule(&row.stored);
        if let Some(command_id) = self.begin_op(id, PendingOpKind::Reset, id_source, actions) {
            actions.push(KeyboardBindingsAction::Reset(ResetBindingRequest {
                command_id,
                default_binding,
                replaced_binding,
            }));
        }
    }

    fn begin_op(
        &mut self,
        row_id: BindingRowId,
        kind: PendingOpKind,
        id_source: &mut dyn FnMut() -> Result<String, IdError>,
        actions: &mut Vec<KeyboardBindingsAction>,
    ) -> Option<String> {
        match new_command_id(&mut *id_source) {
            Ok(command_id) => {
                self.in_flight = Some(InFlightOp {
                    command_id: command_id.clone(),
                    row_id,
                    kind,
                });
                Some(command_id)
            }
            Err(error) => {
                let msg = error.message();
                let notice = Notice::timed(
                    texts::ID_FAILED_NOTICE_ID,
                    NoticeKind::Error,
                    texts::id_failure_notice(msg),
                )
                .with_reason(msg);
                actions.push(KeyboardBindingsAction::Notice(notice));
                None
            }
        }
    }

    fn apply_reply(
        &mut self,
        expected_kind: PendingOpKind,
        command_id: &str,
        result: Result<BindingReply, ClientError>,
        actions: &mut Vec<KeyboardBindingsAction>,
    ) {
        let Some(op) = self.in_flight.take() else {
            return;
        };
        if op.kind != expected_kind || op.command_id != command_id {
            self.in_flight = Some(op);
            return;
        }
        match result {
            Ok(reply) => {
                let bindings = bindings_from_reply(reply);
                self.effective = effective_binding_rules(Some(&bindings));
                self.reconcile_rows(Some(op.row_id));
                actions.push(KeyboardBindingsAction::BindingsApplied(bindings));
            }
            Err(error) => actions.push(refusal_notice(expected_kind, &error)),
        }
    }

    fn cancel_all_recording(&mut self) {
        for row in &mut self.rows {
            if row.recording {
                cancel_row_recording(row);
            }
        }
    }

    fn reset_rows_from_effective(&mut self) {
        self.rows = reconcile_row_list(Vec::new(), &self.effective, None, &mut self.next_row_id);
    }

    fn reconcile_rows_preserving_in_flight(&mut self) {
        let keep_id = self.in_flight.as_ref().map(|op| op.row_id);
        let old_rows: Vec<BindingRow> = std::mem::take(&mut self.rows)
            .into_iter()
            .filter(|row| Some(row.id) == keep_id)
            .collect();
        self.rows = reconcile_row_list(old_rows, &self.effective, None, &mut self.next_row_id);
    }

    fn reconcile_rows(&mut self, completed_row_id: Option<BindingRowId>) {
        let old_rows = std::mem::take(&mut self.rows);
        self.rows = reconcile_row_list(
            old_rows,
            &self.effective,
            completed_row_id,
            &mut self.next_row_id,
        );
    }
}

fn cancel_row_recording(row: &mut BindingRow) {
    row.recording = false;
    row.draft_chord = row
        .before_record_chord
        .take()
        .unwrap_or_else(|| row.stored.chord.clone());
}

fn build_row(id: BindingRowId, effective_index: usize, rule: &KeyboardBindingRule) -> BindingRow {
    BindingRow {
        id,
        effective_index,
        stored: rule.clone(),
        draft_chord: rule.chord.clone(),
        recording: false,
        before_record_chord: None,
    }
}

fn row_preserves_edit(row: &BindingRow, completed_row_id: Option<BindingRowId>) -> bool {
    Some(row.id) != completed_row_id && (row.is_dirty() || row.recording)
}

fn adopt_old_row(
    old: BindingRow,
    effective_index: usize,
    rule: &KeyboardBindingRule,
    completed_row_id: Option<BindingRowId>,
) -> BindingRow {
    if row_preserves_edit(&old, completed_row_id) {
        BindingRow {
            id: old.id,
            effective_index,
            stored: rule.clone(),
            draft_chord: old.draft_chord,
            recording: old.recording,
            before_record_chord: old.before_record_chord,
        }
    } else {
        build_row(old.id, effective_index, rule)
    }
}

fn reconcile_row_list(
    old_rows: Vec<BindingRow>,
    effective: &[KeyboardBindingRule],
    completed_row_id: Option<BindingRowId>,
    next_row_id: &mut BindingRowId,
) -> Vec<BindingRow> {
    let targets: Vec<(usize, &KeyboardBindingRule)> = effective
        .iter()
        .enumerate()
        .filter(|(_, rule)| SLICE_ONE_EDITABLE_ACTIONS.contains(&rule.action.as_str()))
        .collect();
    let mut old_slots: Vec<Option<BindingRow>> = old_rows.into_iter().map(Some).collect();
    let mut matched: Vec<Option<BindingRow>> = (0..targets.len()).map(|_| None).collect();

    let mut ctx: MatchCtx<'_> = (
        targets.as_slice(),
        old_slots.as_mut_slice(),
        matched.as_mut_slice(),
        completed_row_id,
    );
    match_rows(&mut ctx, |row, rule| rules_equal(&row.stored, rule));
    match_rows(&mut ctx, |row, rule| {
        row.stored.action == rule.action && row_preserves_edit(row, completed_row_id)
    });
    match_rows(&mut ctx, |row, rule| row.stored.action == rule.action);

    targets
        .iter()
        .zip(matched)
        .map(|(&(eff_index, rule), slot)| {
            slot.unwrap_or_else(|| {
                let id = *next_row_id;
                *next_row_id = next_row_id.saturating_add(1);
                build_row(id, eff_index, rule)
            })
        })
        .collect()
}

type MatchCtx<'a> = (
    &'a [(usize, &'a KeyboardBindingRule)],
    &'a mut [Option<BindingRow>],
    &'a mut [Option<BindingRow>],
    Option<BindingRowId>,
);

fn match_rows(
    ctx: &mut MatchCtx<'_>,
    predicate: impl Fn(&BindingRow, &KeyboardBindingRule) -> bool,
) {
    let (targets, old_slots, matched, completed_row_id) = ctx;
    for (&(eff_index, rule), out_slot) in targets.iter().zip(matched.iter_mut()) {
        if out_slot.is_some() {
            continue;
        }
        let found = old_slots
            .iter_mut()
            .find(|slot| slot.as_ref().is_some_and(|row| predicate(row, rule)));
        if let Some(old) = found.and_then(Option::take) {
            *out_slot = Some(adopt_old_row(old, eff_index, rule, *completed_row_id));
        }
    }
}

fn to_wire_rule(rule: &KeyboardBindingRule) -> BindingRule {
    BindingRule {
        action: rule.action.clone(),
        chord: rule.chord.clone(),
        condition: rule.condition.clone(),
    }
}

fn bindings_from_reply(reply: BindingReply) -> KeyboardBindings {
    let effective = reply
        .effective
        .into_iter()
        .map(|rule| KeyboardBindingRule {
            action: rule.action,
            chord: rule.chord,
            condition: rule.condition,
        })
        .collect();
    let problems = reply
        .problems
        .into_iter()
        .map(|problem| KeyboardBindingProblem {
            kind: problem.kind,
            place: problem.place,
            message: problem.message,
        })
        .collect();
    KeyboardBindings {
        effective,
        problems,
    }
}

fn unknown_outcome_notice(kind: PendingOpKind) -> KeyboardBindingsAction {
    let is_reset = kind == PendingOpKind::Reset;
    KeyboardBindingsAction::Notice(Notice::timed(
        texts::SAVE_UNKNOWN_NOTICE_ID,
        NoticeKind::Error,
        texts::unknown_outcome_notice(is_reset),
    ))
}

fn refusal_notice(kind: PendingOpKind, error: &ClientError) -> KeyboardBindingsAction {
    if matches!(error.kind(), ClientErrorKind::Transport) {
        return unknown_outcome_notice(kind);
    }
    let words = texts::binding_refusal_words(error);
    let text = match kind {
        PendingOpKind::Save => texts::save_refusal_notice(&words),
        PendingOpKind::Reset => texts::reset_refusal_notice(&words),
    };
    KeyboardBindingsAction::Notice(
        Notice::timed(texts::SAVE_REFUSED_NOTICE_ID, NoticeKind::Error, text).with_reason(&words),
    )
}
