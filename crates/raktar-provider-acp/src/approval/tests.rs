use super::*;
use agent_client_protocol::v1::schema::{
    Diff, ToolCallContent, ToolCallId, ToolCallLocation, ToolCallUpdate, ToolCallUpdateFields,
};
use std::path::PathBuf;

fn changed_paths_for_update(update: &ToolCallUpdate) -> ChangedPaths {
    let mut collector = ChangedPathCollector::default();
    collector.record_update(update);
    collector.into_paths().changed_paths
}

fn update_with_locations(paths: Vec<String>) -> ToolCallUpdate {
    let locations = paths
        .into_iter()
        .map(|path| ToolCallLocation::new(PathBuf::from(path)))
        .collect::<Vec<_>>();
    ToolCallUpdate::new(
        ToolCallId::new("tool-1"),
        ToolCallUpdateFields::new().locations(locations),
    )
}

#[test]
fn changed_paths_keep_up_to_256_absolute_paths() {
    let paths: Vec<String> = (0..MAX_CHANGED_PATHS)
        .map(|index| {
            std::env::temp_dir()
                .join(format!("file-{index}.txt"))
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        changed_paths_for_update(&update_with_locations(paths.clone())),
        ChangedPaths::Known(paths)
    );
}

#[test]
fn changed_paths_unknown_above_the_limit_or_missing() {
    let too_many: Vec<String> = (0..=MAX_CHANGED_PATHS)
        .map(|index| {
            std::env::temp_dir()
                .join(format!("file-{index}.txt"))
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        changed_paths_for_update(&update_with_locations(too_many)),
        ChangedPaths::Unknown
    );
    assert_eq!(
        changed_paths_for_update(&update_with_locations(Vec::new())),
        ChangedPaths::Unknown
    );
    let no_locations = ToolCallUpdate::new(
        ToolCallId::new("tool-1"),
        ToolCallUpdateFields::new().title("Edit"),
    );
    assert_eq!(
        changed_paths_for_update(&no_locations),
        ChangedPaths::Unknown
    );
}

#[test]
fn changed_paths_keep_relative_paths() {
    let update = update_with_locations(vec!["src/lib.rs".to_owned()]);
    assert_eq!(
        changed_paths_for_update(&update),
        ChangedPaths::Known(vec!["src/lib.rs".to_owned()])
    );
}

#[test]
fn changed_paths_include_diff_paths_and_input_path_fields() {
    let inside = std::env::temp_dir()
        .join("workspace")
        .join("inside.txt")
        .to_string_lossy()
        .into_owned();
    let diff_path = std::env::temp_dir()
        .join("outside")
        .join("diff.txt")
        .to_string_lossy()
        .into_owned();
    let input_path = std::env::temp_dir()
        .join("outside")
        .join("input.txt")
        .to_string_lossy()
        .into_owned();
    let update = ToolCallUpdate::new(
        ToolCallId::new("tool-1"),
        ToolCallUpdateFields::new()
            .locations(vec![ToolCallLocation::new(inside.as_str())])
            .content(vec![ToolCallContent::Diff(Diff::new(
                diff_path.as_str(),
                "new text",
            ))])
            .raw_input(serde_json::json!({ "file_path": input_path })),
    );
    match changed_paths_for_update(&update) {
        ChangedPaths::Known(paths) => {
            assert!(paths.contains(&inside));
            assert!(paths.contains(&diff_path));
            assert!(paths.contains(&input_path));
        }
        ChangedPaths::Unknown => panic!("changed paths must be known"),
    }
}
