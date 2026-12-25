//! Words for a refused call from the typed reason of spec 02, 06 and 14.

use raktar_client::{ClientError, ClientErrorKind};
use raktar_wire::{ErrorReason, ErrorTag, Scope};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalArea {
    Project,
    LocalAgent,
}

const PROJECT_SCOPE_NOTE: &str = "This connection cannot add projects.";
const PROJECT_WORKTREE_METADATA: &str =
    "this folder holds only worktree metadata. Choose a worktree folder instead.";
const LOCAL_SCOPE_NOTE: &str = "This connection cannot change the local agent settings.";
const CHECK_SCOPE_NOTE: &str = "This connection cannot run a check.";
const LOCAL_INVALID_VALUE: &str = "a value of the local agent settings is not valid";
const LOCAL_REFUSED: &str = "the server refused the change";
const SETTINGS_REJECTED: &str = "the server rejects its settings file";
const LOCAL_AGENT_UNAVAILABLE: &str = "the local agent is not available";

/// Words for one refusal from its typed tag, reason, required scope or kind.
pub fn error_words(error: &ClientError, area: RefusalArea) -> Option<String> {
    if let Some(refusal) = error.refusal() {
        if refusal.tag == ErrorTag::ScopeDenied {
            return Some(scope_words(refusal.required_scope, area).to_string());
        }
        if let Some(reason) = refusal.reason.as_ref()
            && let Some(words) = reason_words(reason, area)
        {
            return Some(words.to_string());
        }
        return tag_words(refusal.tag, area).map(str::to_string);
    }
    kind_words(error.kind(), area).map(str::to_string)
}

fn scope_words(scope: Option<Scope>, area: RefusalArea) -> &'static str {
    match area {
        RefusalArea::Project => PROJECT_SCOPE_NOTE,
        RefusalArea::LocalAgent => match scope {
            Some(Scope::StateOperate | Scope::StateRead) => CHECK_SCOPE_NOTE,
            _ => LOCAL_SCOPE_NOTE,
        },
    }
}

fn reason_words(reason: &ErrorReason, area: RefusalArea) -> Option<&'static str> {
    match area {
        RefusalArea::Project => project_reason_words(reason),
        RefusalArea::LocalAgent => local_reason_words(reason),
    }
}

fn project_reason_words(reason: &ErrorReason) -> Option<&'static str> {
    match reason {
        ErrorReason::ProjectWorkspaceRootTaken => Some("another active project uses this folder"),
        ErrorReason::ProjectExists => Some("a project with this id already exists"),
        ErrorReason::InvalidRequest => Some("the folder path or title is not valid"),
        ErrorReason::Conflict => Some("a project already uses this folder or id"),
        ErrorReason::Other(text) => project_other_words(text),
        ErrorReason::ThreadExists
        | ErrorReason::ProviderDisabled
        | ErrorReason::UnknownThread
        | ErrorReason::UnknownProject
        | ErrorReason::UnknownProvider
        | ErrorReason::UnknownRequest
        | ErrorReason::RequestEnded
        | ErrorReason::RequestUnavailable
        | ErrorReason::NotFound
        | ErrorReason::InvalidCursor
        | ErrorReason::InvalidLocalAgentSettings
        | ErrorReason::InvalidProviderId => None,
    }
}

fn project_other_words(text: &str) -> Option<&'static str> {
    match text {
        "project-folder-missing" => Some("the folder does not exist"),
        "project-folder-not-directory" => Some("the path is not a folder"),
        "project-folder-create-failed" => Some("the folder could not be created"),
        "project-folder-unreadable" => Some("the folder could not be resolved"),
        "project-wsl-share" => Some("WSL network shares are not supported"),
        "project-worktree-metadata" => Some(PROJECT_WORKTREE_METADATA),
        _ => None,
    }
}

fn local_reason_words(reason: &ErrorReason) -> Option<&'static str> {
    match reason {
        ErrorReason::InvalidRequest | ErrorReason::InvalidLocalAgentSettings => {
            Some(LOCAL_INVALID_VALUE)
        }
        ErrorReason::Conflict => Some(LOCAL_REFUSED),
        ErrorReason::UnknownProvider | ErrorReason::NotFound => Some(LOCAL_AGENT_UNAVAILABLE),
        ErrorReason::ProviderDisabled => Some("the local agent is turned off"),
        ErrorReason::InvalidProviderId => Some("the local agent id is not valid"),
        ErrorReason::Other(text) => match text.as_str() {
            "settings-file-rejected" => Some(SETTINGS_REJECTED),
            "invalid-local-agent-settings" => Some(LOCAL_INVALID_VALUE),
            "invalid-provider-id" => Some("the local agent id is not valid"),
            "unknown-provider" => Some(LOCAL_AGENT_UNAVAILABLE),
            "provider-disabled" => Some("the local agent is turned off"),
            _ => None,
        },
        ErrorReason::ThreadExists
        | ErrorReason::ProjectExists
        | ErrorReason::ProjectWorkspaceRootTaken
        | ErrorReason::UnknownThread
        | ErrorReason::UnknownProject
        | ErrorReason::UnknownRequest
        | ErrorReason::RequestEnded
        | ErrorReason::RequestUnavailable
        | ErrorReason::InvalidCursor => None,
    }
}

fn tag_words(tag: ErrorTag, area: RefusalArea) -> Option<&'static str> {
    match area {
        RefusalArea::Project => project_tag_words(tag),
        RefusalArea::LocalAgent => local_tag_words(tag),
    }
}

fn project_tag_words(tag: ErrorTag) -> Option<&'static str> {
    match tag {
        ErrorTag::InvalidRequest => Some("the folder path or title is not valid"),
        ErrorTag::Conflict => Some("a project already uses this folder or id"),
        ErrorTag::Unauthenticated => Some("the session is not signed in"),
        ErrorTag::ScopeDenied => Some(PROJECT_SCOPE_NOTE),
        ErrorTag::Unavailable => Some("the server is not available"),
        ErrorTag::InternalError => Some("the server had an error"),
        ErrorTag::PayloadTooLarge => Some("the folder path is too long"),
        ErrorTag::VersionUnsupported => Some("the app and the server versions do not fit"),
        ErrorTag::NotFound => None,
    }
}

fn local_tag_words(tag: ErrorTag) -> Option<&'static str> {
    match tag {
        ErrorTag::InvalidRequest => Some(LOCAL_INVALID_VALUE),
        ErrorTag::Conflict => Some(LOCAL_REFUSED),
        ErrorTag::Unauthenticated => Some("the session is not signed in"),
        ErrorTag::ScopeDenied => Some(LOCAL_SCOPE_NOTE),
        ErrorTag::Unavailable => Some("the server is not available"),
        ErrorTag::InternalError => Some("the server had an error"),
        ErrorTag::PayloadTooLarge => Some("the request is too long"),
        ErrorTag::VersionUnsupported => Some("the app and the server versions do not fit"),
        ErrorTag::NotFound => Some(LOCAL_AGENT_UNAVAILABLE),
    }
}

fn kind_words(kind: &ClientErrorKind, area: RefusalArea) -> Option<&'static str> {
    match kind {
        ClientErrorKind::Transport => Some("the connection was lost"),
        ClientErrorKind::Runtime => Some("the connection client is not running"),
        ClientErrorKind::Protocol => Some("the server reply could not be read"),
        ClientErrorKind::Input => Some(match area {
            RefusalArea::Project => "the folder path or title is not valid",
            RefusalArea::LocalAgent => LOCAL_INVALID_VALUE,
        }),
        ClientErrorKind::Server(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use raktar_wire::{ErrorPayload, PAYLOAD_FIELD_REASON};
    use serde_json::{Map, Value};

    use super::*;

    #[test]
    fn e10_worktree_metadata_refusal_asks_for_worktree_folder() {
        let mut details = Map::new();
        details.insert(
            PAYLOAD_FIELD_REASON.to_string(),
            Value::String("project-worktree-metadata".to_string()),
        );
        let error =
            ClientError::server(ErrorPayload::new(ErrorTag::Conflict, "").with_details(details));
        let words = error_words(&error, RefusalArea::Project).expect("worktree metadata words");
        assert_eq!(words, PROJECT_WORKTREE_METADATA);
        assert!(words.contains("worktree metadata"));
        assert!(words.contains("Choose a worktree folder"));
    }
}
