mod manager;

use anyhow::Result;
use futures::{SinkExt, StreamExt};
use splice_core::{
    codec::LengthDelimitedCodec,
    ipc::{IPC_PATH, IpcRequest},
};
use std::fs;
use tokio::{
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
};
use tokio_util::codec::Framed;

use crate::manager::{Manager, ManagerCommand};

#[tokio::main]
async fn main() -> Result<()> {
    let _ = fs::remove_file(IPC_PATH);

    let (manager, tx) = Manager::new(32);

    tokio::spawn(async move {
        manager.run().await;
    });

    let listener = UnixListener::bind(IPC_PATH)?;
    println!("Listening on {}", IPC_PATH);

    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                println!("New client connected");

                let tx = tx.clone();

                tokio::spawn(async move {
                    if let Err(e) = handle_connection(stream, tx).await {
                        eprintln!("Connection error: {}", e);
                    }
                });
            }
            Err(e) => {
                eprintln!("Failed to accept connection: {}", e)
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

                let (resp_tx, resp_rx) = oneshot::channel();

                let cmd = ManagerCommand::HandleIpc { req, resp_tx };

                if manager_tx.send(cmd).await.is_err() {
                    eprintln!("Manager died, closing connection");
                    break;
                }

                if let Ok(response) = resp_rx.await {
                    let resp_bytes = serde_json::to_vec(&response)?;

                    framed.send(resp_bytes).await?;
                }
            }
            Err(e) => {
                eprintln!("Framing error: {}", e);
                break;
            }
        }
    }

    println!("Client disconnected");
    Ok(())
}
