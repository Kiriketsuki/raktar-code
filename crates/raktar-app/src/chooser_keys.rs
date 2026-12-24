//! Pure open list state and keyboard rules of the composer chooser. Spec 10 B91.

use raktar_client::PermissionMode;

use crate::chooser_model::ModelRow;
use crate::permission_mode_view::ModeRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenPanel {
    None,
    Models,
    Modes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChooserOpenState {
    pub panel: OpenPanel,
    pub highlighted_id: Option<String>,
}

impl ChooserOpenState {
    pub fn closed() -> Self {
        Self {
            panel: OpenPanel::None,
            highlighted_id: None,
        }
    }

    pub fn open_models(rows: &[ModelRow]) -> Self {
        let highlighted = open_highlight_models(rows);
        Self {
            panel: OpenPanel::Models,
            highlighted_id: highlighted,
        }
    }

    pub fn open_modes(rows: &[ModeRow]) -> Self {
        let highlighted = open_highlight_modes(rows);
        Self {
            panel: OpenPanel::Modes,
            highlighted_id: highlighted,
        }
    }

    pub fn reconcile(self, model_rows: &[ModelRow], mode_rows: &[ModeRow]) -> Self {
        match self.panel {
            OpenPanel::None => self,
            OpenPanel::Models => {
                let still_there = self
                    .highlighted_id
                    .as_deref()
                    .is_some_and(|id| model_rows.iter().any(|row| row.model_id == id));
                if still_there {
                    self
                } else {
                    Self::open_models(model_rows)
                }
            }
            OpenPanel::Modes => {
                let still_there = self
                    .highlighted_id
                    .as_deref()
                    .is_some_and(|id| mode_rows.iter().any(|row| row.mode.as_str() == id));
                if still_there {
                    self
                } else {
                    Self::open_modes(mode_rows)
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChooserKey {
    Up,
    Down,
    Home,
    End,
    Enter,
    Space,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChooserAction {
    None,
    Highlighted(String),
    ChooseModel {
        provider_id: String,
        model_id: String,
    },
    ChooseMode(PermissionMode),
}

fn model_pairs(rows: &[ModelRow]) -> Vec<(String, bool)> {
    rows.iter()
        .map(|row| (row.model_id.clone(), row.enabled))
        .collect()
}

fn mode_pairs(rows: &[ModeRow]) -> Vec<(String, bool)> {
    rows.iter()
        .map(|row| (row.mode.as_str().to_string(), row.enabled))
        .collect()
}

fn step_enabled(rows: &[(String, bool)], current: Option<&str>, forward: bool) -> Option<String> {
    let len = rows.len();
    if len == 0 {
        return None;
    }
    let start = current.and_then(|id| rows.iter().position(|(key, _)| key == id));
    let mut index = match (start, forward) {
        (Some(index), true) => (index.saturating_add(1)) % len,
        (Some(index), false) => (index.saturating_add(len).saturating_sub(1)) % len,
        (None, true) => 0,
        (None, false) => len.saturating_sub(1),
    };
    for _ in 0..len {
        if let Some((key, true)) = rows.get(index) {
            return Some(key.clone());
        }
        index = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
    }
    None
}

fn jump_enabled(rows: &[(String, bool)], last: bool) -> Option<String> {
    let found = if last {
        rows.iter().rev().find(|(_, enabled)| *enabled)
    } else {
        rows.iter().find(|(_, enabled)| *enabled)
    };
    found.map(|(key, _)| key.clone())
}

fn target_for_key(
    rows: &[(String, bool)],
    current: Option<&str>,
    key: ChooserKey,
) -> Option<String> {
    match key {
        ChooserKey::Up => step_enabled(rows, current, false),
        ChooserKey::Down => step_enabled(rows, current, true),
        ChooserKey::Home => jump_enabled(rows, false),
        ChooserKey::End => jump_enabled(rows, true),
        _ => None,
    }
}

fn open_highlight_models(rows: &[ModelRow]) -> Option<String> {
    let selected = rows
        .iter()
        .find(|row| row.selected && row.enabled)
        .map(|row| row.model_id.clone());
    selected.or_else(|| jump_enabled(&model_pairs(rows), false))
}

fn open_highlight_modes(rows: &[ModeRow]) -> Option<String> {
    let selected = rows
        .iter()
        .find(|row| row.selected && row.enabled)
        .map(|row| row.mode.as_str().to_string());
    selected.or_else(|| jump_enabled(&mode_pairs(rows), false))
}

/// The child of the list that holds the mark. The header of the models is child 0.
pub(crate) fn highlight_child_index(
    state: &ChooserOpenState,
    model_rows: &[ModelRow],
    mode_rows: &[ModeRow],
    has_header: bool,
) -> Option<usize> {
    let id = state.highlighted_id.as_deref()?;
    match state.panel {
        OpenPanel::None => None,
        OpenPanel::Models => model_rows
            .iter()
            .position(|row| row.model_id == id)
            .map(|index| index + usize::from(has_header)),
        OpenPanel::Modes => mode_rows.iter().position(|row| row.mode.as_str() == id),
    }
}

pub fn chooser_key_action(
    state: &ChooserOpenState,
    model_rows: &[ModelRow],
    mode_rows: &[ModeRow],
    key: ChooserKey,
) -> (ChooserOpenState, ChooserAction) {
    match state.panel {
        OpenPanel::None => (state.clone(), ChooserAction::None),
        OpenPanel::Models => models_key_action(state, model_rows, key),
        OpenPanel::Modes => modes_key_action(state, mode_rows, key),
    }
}

fn highlight_action(
    panel: OpenPanel,
    rows: &[(String, bool)],
    current: Option<&str>,
    key: ChooserKey,
    state: &ChooserOpenState,
) -> (ChooserOpenState, ChooserAction) {
    match target_for_key(rows, current, key) {
        Some(id) => (
            ChooserOpenState {
                panel,
                highlighted_id: Some(id.clone()),
            },
            ChooserAction::Highlighted(id),
        ),
        None => (state.clone(), ChooserAction::None),
    }
}

fn models_key_action(
    state: &ChooserOpenState,
    rows: &[ModelRow],
    key: ChooserKey,
) -> (ChooserOpenState, ChooserAction) {
    match key {
        ChooserKey::Enter | ChooserKey::Space => {
            let picked = state.highlighted_id.as_deref().and_then(|id| {
                rows.iter()
                    .find(|row| row.model_id == id && row.enabled)
                    .map(|row| (row.provider_id.clone(), row.model_id.clone()))
            });
            match picked {
                Some((provider_id, model_id)) => (
                    ChooserOpenState::closed(),
                    ChooserAction::ChooseModel {
                        provider_id,
                        model_id,
                    },
                ),
                None => (state.clone(), ChooserAction::None),
            }
        }
        other => highlight_action(
            OpenPanel::Models,
            &model_pairs(rows),
            state.highlighted_id.as_deref(),
            other,
            state,
        ),
    }
}

fn modes_key_action(
    state: &ChooserOpenState,
    rows: &[ModeRow],
    key: ChooserKey,
) -> (ChooserOpenState, ChooserAction) {
    match key {
        ChooserKey::Enter | ChooserKey::Space => {
            let picked = state.highlighted_id.as_deref().and_then(|id| {
                rows.iter()
                    .find(|row| row.mode.as_str() == id && row.enabled)
                    .map(|row| row.mode)
            });
            match picked {
                Some(mode) => (ChooserOpenState::closed(), ChooserAction::ChooseMode(mode)),
                None => (state.clone(), ChooserAction::None),
            }
        }
        other => highlight_action(
            OpenPanel::Modes,
            &mode_pairs(rows),
            state.highlighted_id.as_deref(),
            other,
            state,
        ),
    }
}
