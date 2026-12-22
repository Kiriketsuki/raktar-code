use std::sync::Arc;

use tokio::sync::{Semaphore, oneshot};

use crate::error::HostErrorTag;
use crate::messages::{FileDiffRequest, HostReply, RepositoryStateRequest};
use crate::task::{HostConfig, send_reply};

pub(crate) fn handle_read_repository_state(
    config: &HostConfig,
    git_reads: &Arc<Semaphore>,
    request: RepositoryStateRequest,
    reply: oneshot::Sender<HostReply>,
) {
    let config = config.clone();
    let git_reads = Arc::clone(git_reads);
    tokio::spawn(async move {
        let response = match git_reads.acquire_owned().await {
            Ok(_permit) => match crate::git_state::read_repository_state(&config, &request).await {
                Ok(state) => HostReply::RepositoryState { state },
                Err(error) => HostReply::Error { error },
            },
            Err(_error) => HostReply::error(HostErrorTag::HostUnavailable),
        };
        send_reply(reply, response);
    });
}

pub(crate) fn handle_read_file_diff(
    config: &HostConfig,
    git_reads: &Arc<Semaphore>,
    request: FileDiffRequest,
    reply: oneshot::Sender<HostReply>,
) {
    let config = config.clone();
    let git_reads = Arc::clone(git_reads);
    tokio::spawn(async move {
        let response = match git_reads.acquire_owned().await {
            Ok(_permit) => match crate::git_diff::read_file_diff(&config, &request).await {
                Ok(diff) => HostReply::FileDiff { diff },
                Err(error) => HostReply::Error { error },
            },
            Err(_error) => HostReply::error(HostErrorTag::HostUnavailable),
        };
        send_reply(reply, response);
    });
}
