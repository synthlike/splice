use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use futures::{SinkExt, StreamExt};
use splice_core::{codec::LengthDelimitedCodec, ipc::IPC_PATH, ipc::IpcRequest, ipc::IpcResponse};
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

#[derive(Parser)]
#[command(name = "splice")]
#[command(about = "Ethereum devp2p client", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Connect the daemon to a remote peer
    Connect {
        /// The Enode URL
        target: String,
    },
    /// Check the status of the daemon
    Status,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let request = match cli.command {
        Commands::Status => IpcRequest::Status,
        Commands::Connect { target } => IpcRequest::Connect { target },
    };

    send_ipc_command(request).await?;
    Ok(())
}

async fn send_ipc_command(req: IpcRequest) -> Result<()> {
    let stream = UnixStream::connect(IPC_PATH)
        .await
        .context("Could not connect to daemon. Is 'splice-daemon' running?")?;

    let mut framed = Framed::new(stream, LengthDelimitedCodec);

    let req_bytes = serde_json::to_vec(&req)?;
    framed.send(req_bytes).await?;

    if let Some(res) = framed.next().await {
        match res {
            Ok(bytes) => {
                let response: IpcResponse = serde_json::from_slice(&bytes)?;
                handle_response(response);
            }
            Err(e) => eprintln!("Error reading frame: {}", e),
        }
    } else {
        eprintln!("Daemon closed connection without response");
    }

    Ok(())
}

fn handle_response(resp: IpcResponse) {
    match resp {
        IpcResponse::Ok => println!("Success"),
        IpcResponse::Error(e) => eprintln!("Error: {}", e),
        IpcResponse::Status { connected, peer } => {
            println!("Status:");
            println!("  Connected: {}", connected);
            if let Some(p) = peer {
                println!("  Peer: {}", p);
            }
        }
        _ => println!("Received: {:?}", resp),
    }
}
