//! Pure catalog event and action mapping for the stream controller.

use raktar_client::{CatalogAction, CatalogEvent, CatalogStreamEvent, ProfileStamp};

use super::StreamAction;

pub(super) fn profile_parts(profile: Option<&ProfileStamp>) -> (String, Option<i64>) {
    match profile {
        Some(stamp) => (stamp.server_version.clone(), stamp.migration_head),
        None => (String::new(), None),
    }
}

pub(super) fn reconnect_catalog_event(profile: Option<&ProfileStamp>) -> CatalogEvent {
    let (server_version, migration_head) = profile_parts(profile);
    CatalogEvent::Reconnect {
        server_version,
        migration_head,
    }
}

pub(super) fn map_catalog_action(
    open: &mut bool,
    action: CatalogAction,
    actions: &mut Vec<StreamAction>,
) {
    match action {
        CatalogAction::None => {}
        CatalogAction::Open(cursor) => {
            *open = true;
            actions.push(StreamAction::SubscribeCatalog(cursor));
        }
        CatalogAction::Reload => {
            *open = true;
            actions.push(StreamAction::ReloadCatalog);
        }
        CatalogAction::Close => {
            *open = false;
            actions.push(StreamAction::CloseCatalog);
        }
    }
}

pub(super) fn map_catalog_stream_event(
    event: CatalogStreamEvent,
    profile: Option<&ProfileStamp>,
) -> (CatalogEvent, bool, bool) {
    match event {
        CatalogStreamEvent::Snapshot(snapshot) => {
            let (server_version, migration_head) = profile_parts(profile);
            (
                CatalogEvent::Snapshot {
                    snapshot,
                    server_version,
                    migration_head,
                },
                false,
                true,
            )
        }
        CatalogStreamEvent::Update(update) => (CatalogEvent::Update(update), false, true),
        CatalogStreamEvent::Marker(cursor) => (CatalogEvent::Marker(cursor), false, true),
        // A stream error keeps the rows and starts the retry wait of E8.
        CatalogStreamEvent::Error(_) | CatalogStreamEvent::Failed(_) => {
            (CatalogEvent::StreamClosed, true, false)
        }
        CatalogStreamEvent::Closed => (CatalogEvent::StreamClosed, true, false),
    }
}
