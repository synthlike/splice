mod manager;
mod session;

use anyhow::Result;
use futures::{SinkExt, StreamExt};
use splice_core::{
    codec::LengthDelimitedCodec,
    ipc::{IPC_PATH, IpcRequest, IpcResponse},
};
use std::fs;
use tokio::{
    net::{UnixListener, UnixStream},
    sync::{broadcast::error::RecvError, mpsc, oneshot},
};
use tokio_util::codec::Framed;
use tracing::{debug, error, info, warn};
use tracing_subscriber::EnvFilter;

use crate::manager::{Manager, ManagerCommand};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let _ = fs::remove_file(IPC_PATH);

    let (manager, tx) = Manager::new(64);

    tokio::spawn(async move {
        manager.run().await;
    });

    let listener = UnixListener::bind(IPC_PATH)?;
    info!(path = IPC_PATH, "splice-daemon listening");

    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                debug!("New IPC client connected");

                let tx = tx.clone();

                tokio::spawn(async move {
                    if let Err(e) = handle_connection(stream, tx).await {
                        warn!(error = %e, "IPC connection error");
                    }
                });
            }
            Err(e) => {
                error!(error = %e, "Failed to accept IPC connection");
            }
        }
    }
}

async fn handle_connection(
    stream: UnixStream,
    manager_tx: mpsc::Sender<ManagerCommand>,
) -> Result<()> {
    let mut framed = Framed::new(stream, LengthDelimitedCodec);

    while let Some(frame_result) = framed.next().await {
        match frame_result {
            Ok(frame_bytes) => {
                let req: IpcRequest = serde_json::from_slice(&frame_bytes)?;

                if matches!(req, IpcRequest::Watch) {
                    handle_watch(&mut framed, &manager_tx).await?;
                    break;
                }

                let (resp_tx, resp_rx) = oneshot::channel();
                let cmd = ManagerCommand::HandleIpc { req, resp_tx };

                if manager_tx.send(cmd).await.is_err() {
                    error!("Manager died, closing IPC connection");
                    break;
                }

                if let Ok(response) = resp_rx.await {
                    let resp_bytes = serde_json::to_vec(&response)?;
                    framed.send(resp_bytes).await?;
                }
            }
            Err(e) => {
                warn!(error = %e, "IPC framing error");
                break;
            }
        }
    }

    debug!("IPC client disconnected");
    Ok(())
}

async fn handle_watch(
    framed: &mut Framed<UnixStream, LengthDelimitedCodec>,
    manager_tx: &mpsc::Sender<ManagerCommand>,
) -> Result<()> {
    let (resp_tx, resp_rx) = oneshot::channel();
    if manager_tx
        .send(ManagerCommand::SubscribeWatch { resp_tx })
        .await
        .is_err()
    {
        return Ok(());
    }

    let mut events_rx = resp_rx.await?;
    loop {
        match events_rx.recv().await {
            Ok(event) => {
                let resp_bytes = serde_json::to_vec(&IpcResponse::Event(event))?;
                if framed.send(resp_bytes).await.is_err() {
                    break;
                }
            }
            Err(RecvError::Lagged(skipped)) => {
                warn!(skipped, "Watch subscriber lagged behind event stream");
            }
            Err(RecvError::Closed) => break,
        }
    }

    Ok(())
}
