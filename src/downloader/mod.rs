use std::sync::Arc;

use gosh_dl::{
    DownloadEngine, DownloadEvent, DownloadId, DownloadOptions, DownloadProgress, DownloadStatus,
    EngineError,
};
use tokio::sync::broadcast::error::RecvError;

pub mod client;
pub mod download;
pub mod error;
pub mod progress;
pub mod proxy;

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("Download is failed: {engine_error}")]
    Failed {
        retryable: bool,
        engine_error: String,
    },
    #[error("status not found for download {0}")]
    StatusNotFound(DownloadId),
}

#[derive(Clone)]
pub struct Downloader {
    pub engine: Arc<DownloadEngine>,
    pub download_options: DownloadOptions,
}

pub async fn start_download(
    engine: &DownloadEngine,
    url: &str,
    options: DownloadOptions,
) -> Result<(DownloadId, tokio::sync::broadcast::Receiver<DownloadEvent>), EngineError> {
    let events = engine.subscribe();
    let id = engine.add_http(url, options).await?;
    Ok((id, events))
}

pub async fn download_result<F: Fn(DownloadProgress)>(
    engine: &DownloadEngine,
    id: DownloadId,
    mut events: tokio::sync::broadcast::Receiver<DownloadEvent>,
    on_progress: F,
) -> Result<DownloadStatus, DownloadError> {
    loop {
        match events.recv().await {
            Ok(DownloadEvent::Completed { id: event_id }) if event_id == id => {
                return engine.status(id).ok_or(DownloadError::StatusNotFound(id));
            }

            Ok(DownloadEvent::Failed {
                id: event_id,
                error,
                retryable,
            }) if event_id == id => {
                return Err(DownloadError::Failed {
                    retryable,
                    engine_error: error,
                });
            }

            Ok(DownloadEvent::Progress {
                id: event_id,
                progress,
            }) if event_id == id => on_progress(progress),

            Err(RecvError::Lagged(skipped)) => {
                eprintln!("Warning: skipped {skipped} download events");
            }

            Err(RecvError::Closed) => {
                return engine.status(id).ok_or(DownloadError::StatusNotFound(id));
            }

            Ok(_) => {}
        }
    }
}
