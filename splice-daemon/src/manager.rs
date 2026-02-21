use splice_core::ipc::{IpcRequest, IpcResponse};
use tokio::sync::{mpsc, oneshot};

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
                    self.handle_ipc(req, resp_tx);
                }
            }
        }
    }

    fn handle_ipc(&mut self, req: IpcRequest, resp_tx: oneshot::Sender<IpcResponse>) {
        println!("Handling RPC request: {:?}", req);

        let response = match req {
            IpcRequest::Connect { target } => {
                println!("Manager: connecting to {}", target);
                self.connected_peer = Some(target.clone());
                IpcResponse::Ok
            }
            IpcRequest::Status => IpcResponse::Status {
                connected: self.connected_peer.is_some(),
                peer: None, // not implemented,
            },
            _ => IpcResponse::Error("not implemented".to_string()),
        };

        let _ = resp_tx.send(response);
    }
}
