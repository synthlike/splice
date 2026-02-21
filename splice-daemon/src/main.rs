use anyhow::Result;
use futures::StreamExt;
use splice_core::{codec::LengthDelimitedCodec, ipc::IpcRequest};
use std::fs;
use tokio::net::{UnixListener, UnixStream};
use tokio_util::codec::Framed;

const IPC_PATH: &str = "/tmp/splice.ipc";

#[tokio::main]
async fn main() -> Result<()> {
    let _ = fs::remove_file(IPC_PATH);

    let listener = UnixListener::bind(IPC_PATH)?;
    println!("Listening on {}", IPC_PATH);

    loop {
        match listener.accept().await {
            Ok((stream, _addr)) => {
                println!("New client connected");

                tokio::spawn(async move {
                    if let Err(e) = handle_connection(stream).await {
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

async fn handle_connection(stream: UnixStream) -> Result<()> {
    let mut framed = Framed::new(stream, LengthDelimitedCodec);

    while let Some(frame_result) = framed.next().await {
        match frame_result {
            Ok(frame_bytes) => {
                let req: IpcRequest = serde_json::from_slice(&frame_bytes)?;

                println!("Received command: {:?}", req);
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
