use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;

use crate::db::{Database, MatchRecord, Storage};
use crate::protocol::{ClientMessage, ErrorPayload, ServerMessage, UserPublic};

use super::RoomHandle;

pub async fn handle_socket(
    socket: WebSocket,
    room: RoomHandle,
    db: Database,
    user: UserPublic,
    prefer_spectate: bool,
) {
    let (tx, mut rx) = mpsc::unbounded_channel::<ServerMessage>();

    let conn_id = {
        let mut guard = room.lock().await;
        match guard.register_connection(&user, prefer_spectate, tx.clone()) {
            Ok((conn_id, _viewer)) => conn_id,
            Err((code, msg)) => {
                let mut socket = socket;
                let err_msg = ServerMessage::Error {
                    payload: ErrorPayload {
                        code: code.to_string(),
                        message: msg.to_string(),
                    },
                };
                if let Ok(text) = serde_json::to_string(&err_msg) {
                    let _ = socket.send(Message::Text(text.into())).await;
                }
                let _ = socket.close().await;
                return;
            }
        }
    };

    let (mut ws_sink, mut ws_stream) = socket.split();

    let send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let Ok(text) = serde_json::to_string(&msg) else {
                continue;
            };
            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(frame)) = ws_stream.next().await {
        match frame {
            Message::Text(text) => {
                let parsed: Result<ClientMessage, _> = serde_json::from_str(&text);
                match parsed {
                    Ok(ClientMessage::Ping) => {
                        let _ = tx.send(ServerMessage::Pong);
                    }
                    Ok(ClientMessage::Ready { ready }) => {
                        let mut guard = room.lock().await;
                        guard.handle_ready(conn_id, ready);
                    }
                    Ok(ClientMessage::Start) => {
                        let mut guard = room.lock().await;
                        guard.handle_start(conn_id);
                    }
                    Ok(ClientMessage::SwitchSeat { seat }) => {
                        let mut guard = room.lock().await;
                        guard.handle_switch_seat(conn_id, seat);
                    }
                    Ok(ClientMessage::Rematch) => {
                        let mut guard = room.lock().await;
                        guard.handle_rematch(conn_id);
                    }
                    Ok(ClientMessage::Action(payload)) => {
                        let record = {
                            let mut guard = room.lock().await;
                            guard.handle_action(conn_id, payload)
                        };
                        if let Some(rec) = record {
                            persist_match_record(&db, &rec).await;
                        }
                    }
                    Ok(ClientMessage::Leave) => {
                        let (should_close, record) = {
                            let mut guard = room.lock().await;
                            guard.handle_leave(conn_id)
                        };
                        if let Some(rec) = record {
                            persist_match_record(&db, &rec).await;
                        }
                        if should_close {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(ServerMessage::Error {
                            payload: ErrorPayload {
                                code: "invalid_message".to_string(),
                                message: format!("无法解析消息: {err}"),
                            },
                        });
                    }
                }
            }
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) | Message::Binary(_) => {}
        }
    }

    {
        let mut guard = room.lock().await;
        guard.unregister_connection(conn_id);
    }

    send_task.abort();
}

pub async fn persist_match_record(db: &Database, record: &MatchRecord) {
    if let Err(err) = db.save_match_record(record).await {
        tracing::error!(
            match_id = %record.id,
            room_code = %record.room_code,
            error = %err,
            "failed to save match record"
        );
    }
}
