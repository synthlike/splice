use crate::session::{PeerSession, SessionCommand, SessionInfo};
use splice_core::{
    enode::Enode,
    ipc::{IpcRequest, IpcResponse, PeerEvent},
    p2p::Capability,
    peer_id::PeerId,
};
use tokio::sync::{broadcast, mpsc, oneshot};
use tracing::{debug, info};

#[derive(Debug)]
pub enum ManagerCommand {
    HandleIpc {
        req: IpcRequest,
        resp_tx: oneshot::Sender<IpcResponse>,
    },
    SubscribeWatch {
        resp_tx: oneshot::Sender<broadcast::Receiver<PeerEvent>>,
    },
    SessionClosed {
        peer: PeerId,
    },
}

struct ActiveSession {
    info: SessionInfo,
    cmd_tx: mpsc::Sender<SessionCommand>,
}

pub struct Manager {
    rx: mpsc::Receiver<ManagerCommand>,
    self_tx: mpsc::Sender<ManagerCommand>,
    events_tx: broadcast::Sender<PeerEvent>,
    active_session: Option<ActiveSession>,
}

impl Manager {
    pub fn new(buffer: usize) -> (Self, mpsc::Sender<ManagerCommand>) {
        let (tx, rx) = mpsc::channel(buffer);
        let (events_tx, _) = broadcast::channel(256);
        let manager = Manager {
            rx,
            self_tx: tx.clone(),
            events_tx,
            active_session: None,
        };
        (manager, tx)
    }

    pub async fn run(mut self) {
        info!("Manager started");

        while let Some(cmd) = self.rx.recv().await {
            match cmd {
                ManagerCommand::HandleIpc { req, resp_tx } => {
                    self.handle_ipc(req, resp_tx).await;
                }
                ManagerCommand::SubscribeWatch { resp_tx } => {
                    let _ = resp_tx.send(self.events_tx.subscribe());
                }
                ManagerCommand::SessionClosed { peer } => {
                    if self
                        .active_session
                        .as_ref()
                        .is_some_and(|s| s.info.peer == peer)
                    {
                        info!(%peer, "Active peer session closed");
                        self.active_session = None;
                    }
                }
            }
        }
    }

    async fn handle_ipc(&mut self, req: IpcRequest, resp_tx: oneshot::Sender<IpcResponse>) {
        debug!(?req, "Handling IPC request");

        let response = match req {
            IpcRequest::Connect {
                target,
                capabilities,
                auto_eth_status,
                auto_reply,
            } => {
                self.handle_connect(target, capabilities, auto_eth_status, auto_reply)
                    .await
            }

            IpcRequest::Send {
                target,
                payload,
                compression,
            } => {
                if let Some(session) = &self.active_session {
                    let (tx, rx) = oneshot::channel();
                    let cmd = SessionCommand::Send {
                        target,
                        payload,
                        compression,
                        resp_tx: tx,
                    };
                    if session.cmd_tx.send(cmd).await.is_err() {
                        self.active_session = None;
                        IpcResponse::Error("peer session is no longer running".to_string())
                    } else {
                        match rx.await {
                            Ok(Ok(())) => IpcResponse::Ok,
                            Ok(Err(e)) => IpcResponse::Error(e),
                            Err(_) => IpcResponse::Error("session dropped response".to_string()),
                        }
                    }
                } else {
                    IpcResponse::Error("not connected to any peer".to_string())
                }
            }

            IpcRequest::Status => match &self.active_session {
                Some(session) => IpcResponse::Status {
                    connected: true,
                    peer: Some(session.info.peer),
                    remote_client_id: Some(session.info.remote_client_id.clone()),
                    negotiated: session.info.negotiated.clone(),
                },
                None => IpcResponse::Status {
                    connected: false,
                    peer: None,
                    remote_client_id: None,
                    negotiated: Vec::new(),
                },
            },

            IpcRequest::Disconnect { reason } => {
                if let Some(session) = self.active_session.take() {
                    let (tx, rx) = oneshot::channel();
                    let _ = session
                        .cmd_tx
                        .send(SessionCommand::Disconnect {
                            reason,
                            resp_tx: tx,
                        })
                        .await;
                    match rx.await {
                        Ok(Ok(())) => IpcResponse::Ok,
                        Ok(Err(e)) => IpcResponse::Error(e),
                        Err(_) => IpcResponse::Ok,
                    }
                } else {
                    IpcResponse::Error("not connected to any peer".to_string())
                }
            }

            IpcRequest::Watch => {
                IpcResponse::Error("Watch must be handled as a streaming IPC request".to_string())
            }
        };

        let _ = resp_tx.send(response);
    }

    async fn handle_connect(
        &mut self,
        target: String,
        capabilities: Option<Vec<Capability>>,
        auto_eth_status: bool,
        auto_reply: bool,
    ) -> IpcResponse {
        if let Some(existing) = &self.active_session {
            return IpcResponse::Error(format!(
                "already connected to {} (disconnect first)",
                existing.info.peer
            ));
        }

        let enode = match target.parse::<Enode>() {
            Ok(e) => e,
            Err(e) => return IpcResponse::Error(format!("invalid enode: {e}")),
        };

        let caps = capabilities
            .unwrap_or_else(|| vec![Capability::new("eth", 68), Capability::new("eth", 69)]);
        let (cmd_tx, cmd_rx) = mpsc::channel(64);
        let (close_tx, close_rx) = oneshot::channel();

        match PeerSession::connect(
            enode,
            caps,
            auto_eth_status,
            auto_reply,
            cmd_rx,
            self.events_tx.clone(),
            close_tx,
        )
        .await
        {
            Ok((session, info)) => {
                let manager_tx = self.self_tx.clone();
                tokio::spawn(async move {
                    session.run().await;
                });
                tokio::spawn(async move {
                    if let Ok(peer) = close_rx.await {
                        let _ = manager_tx
                            .send(ManagerCommand::SessionClosed { peer })
                            .await;
                    }
                });

                self.active_session = Some(ActiveSession { info, cmd_tx });
                IpcResponse::Ok
            }
            Err(e) => IpcResponse::Error(format!("connection failed: {e:#}")),
        }
    }
}
