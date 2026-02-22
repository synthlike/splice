use alloy_primitives::B512;
use anyhow::Result;
use reth_ecies::stream::ECIESStream;
use secp256k1::{generate_keypair, rand};
use splice_core::{
    enode::Enode,
    ipc::{IpcRequest, IpcResponse},
};
use tokio::{
    net::TcpStream,
    sync::{mpsc, oneshot},
};

#[derive(Debug)]
pub enum ManagerCommand {
    HandleIpc {
        req: IpcRequest,
        resp_tx: oneshot::Sender<IpcResponse>,
    },
}

pub struct Manager {
    rx: mpsc::Receiver<ManagerCommand>,
    connected_peer: Option<String>,
}

impl Manager {
    pub fn new(buffer: usize) -> (Self, mpsc::Sender<ManagerCommand>) {
        let (tx, rx) = mpsc::channel(buffer);
        let manager = Manager {
            rx,
            connected_peer: None,
        };
        (manager, tx)
    }

    pub async fn run(mut self) {
        println!("Manager started");

        while let Some(cmd) = self.rx.recv().await {
            match cmd {
                ManagerCommand::HandleIpc { req, resp_tx } => {
                    self.handle_ipc(req, resp_tx).await;
                }
            }
        }
    }

    async fn handle_ipc(&mut self, req: IpcRequest, resp_tx: oneshot::Sender<IpcResponse>) {
        println!("Handling RPC request: {:?}", req);

        let response = match req {
            IpcRequest::Connect { target } => match target.parse::<Enode>() {
                Ok(enode) => match self.connect_to_node(enode).await {
                    Ok(_) => IpcResponse::Ok,
                    Err(e) => IpcResponse::Error(format!("Connection failed: {}", e)),
                },
                Err(e) => IpcResponse::Error(format!("Invalid Enode: {}", e)),
            },
            IpcRequest::Status => IpcResponse::Status {
                connected: self.connected_peer.is_some(),
                peer: None, // not implemented,
            },
            _ => IpcResponse::Error("not implemented".to_string()),
        };

        let _ = resp_tx.send(response);
    }

    async fn connect_to_node(&mut self, enode: Enode) -> Result<()> {
        println!("Connecting to {}", enode.address);

        let stream = TcpStream::connect(enode.address).await?;

        let (secret_key, _) = generate_keypair(&mut rand::thread_rng());

        let remote_id = B512::from(enode.id.0);

        let _ = ECIESStream::connect(stream, secret_key, remote_id).await?;

        self.connected_peer = Some(enode.to_string());

        Ok(())
    }
}
