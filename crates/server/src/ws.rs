//! One WebSocket session: parses client messages and forwards them to the
//! room; a writer task sends the room's messages and keep-alive pings.

use crate::protocol::{ClientMsg, ErrorCode, ServerMsg};
use crate::room::{Conn, Room, RoomError};
use crate::{lock, AppState};
use axum::extract::ws::{Message, WebSocket};
use engine::PlayerId;
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// Keeps idle connections open through proxies.
const PING_EVERY: Duration = Duration::from_secs(25);

struct Session {
    state: AppState,
    conn_id: u64,
    tx: UnboundedSender<String>,
    joined: Option<(Arc<Mutex<Room>>, PlayerId)>,
}

impl Session {
    fn handle(&mut self, msg: ClientMsg) -> Result<(), RoomError> {
        match msg {
            ClientMsg::Join { room, token, name } => {
                if self.joined.is_some() {
                    return Err(RoomError::new(
                        ErrorCode::AlreadyJoined,
                        "this connection has already joined a room",
                    ));
                }
                let room = self
                    .state
                    .room(&room)
                    .ok_or_else(|| RoomError::new(ErrorCode::RoomNotFound, "no such room"))?;
                let conn = Conn {
                    id: self.conn_id,
                    tx: self.tx.clone(),
                };
                let seat = lock(&room).join(token.as_deref(), name, conn)?;
                self.joined = Some((room, seat));
                Ok(())
            }
            ClientMsg::Start => {
                let (room, seat) = self.seat()?;
                let result = lock(room).start(*seat, self.conn_id);
                result
            }
            ClientMsg::Act { mv } => {
                let (room, seat) = self.seat()?;
                let result = lock(room).act(*seat, self.conn_id, mv);
                result
            }
        }
    }

    fn seat(&self) -> Result<&(Arc<Mutex<Room>>, PlayerId), RoomError> {
        self.joined
            .as_ref()
            .ok_or_else(|| RoomError::new(ErrorCode::NotJoined, "join a room first"))
    }
}

pub async fn session(socket: WebSocket, state: AppState) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        ping.tick().await;
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(text) => {
                        if sink.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                },
                _ = ping.tick() => {
                    if sink.send(Message::Ping(Default::default())).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });

    let mut session = Session {
        conn_id: state.next_conn_id(),
        state,
        tx,
        joined: None,
    };
    while let Some(Ok(msg)) = stream.next().await {
        let text = match msg {
            Message::Text(t) => t,
            Message::Close(_) => break,
            _ => continue,
        };
        let result = match serde_json::from_str::<ClientMsg>(text.as_str()) {
            Ok(m) => session.handle(m),
            Err(e) => Err(RoomError::new(ErrorCode::BadRequest, e.to_string())),
        };
        if let Err(e) = result {
            let _ = session.tx.send(ServerMsg::from(e).to_json());
        }
    }
    if let Some((room, seat)) = session.joined.take() {
        lock(&room).disconnect(seat, session.conn_id);
    }
    drop(session);
    writer.abort();
}

impl From<RoomError> for ServerMsg {
    fn from(e: RoomError) -> Self {
        e.to_msg()
    }
}
