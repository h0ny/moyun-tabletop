use std::collections::VecDeque;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{broadcast, mpsc};

use crate::db::Database;
use crate::protocol::{ClientMessage, ErrorPayload, ServerMessage, UserPublic};

use super::instance::PersistedMatch;
use super::RoomHandle;

const OUTBOUND_QUEUE_CAP: usize = 256;
const WS_MSG_LIMIT_PER_SEC: usize = 40;
const WS_RATE_WINDOW: Duration = Duration::from_secs(1);

pub async fn handle_socket(
    socket: WebSocket,
    room: RoomHandle,
    db: Database,
    user: UserPublic,
    session_id: String,
    mut logout_rx: broadcast::Receiver<String>,
    prefer_spectate: bool,
) {
    let (tx, mut rx) = mpsc::channel::<ServerMessage>(OUTBOUND_QUEUE_CAP);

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

    let mut send_task = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let Ok(text) = serde_json::to_string(&msg) else {
                continue;
            };
            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
        let _ = ws_sink.send(Message::Close(None)).await;
    });

    let mut msg_timestamps: VecDeque<Instant> = VecDeque::with_capacity(WS_MSG_LIMIT_PER_SEC);

    loop {
        let frame_opt = tokio::select! {
            biased;
            res = logout_rx.recv() => {
                match res {
                    Ok(revoked_sid) if revoked_sid == session_id => break,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = &mut send_task => break,
            frame = ws_stream.next() => frame,
        };

        let Some(Ok(frame)) = frame_opt else {
            break;
        };

        match frame {
            Message::Text(text) => {
                let now = Instant::now();
                while let Some(&front) = msg_timestamps.front() {
                    if now.duration_since(front) >= WS_RATE_WINDOW {
                        msg_timestamps.pop_front();
                    } else {
                        break;
                    }
                }
                if msg_timestamps.len() >= WS_MSG_LIMIT_PER_SEC {
                    let _ = tx.try_send(ServerMessage::Error {
                        payload: ErrorPayload {
                            code: "rate_limited".to_string(),
                            message: "消息发送过于频繁，请稍后再试".to_string(),
                        },
                    });
                    continue;
                }
                msg_timestamps.push_back(now);

                let parsed: Result<ClientMessage, _> = serde_json::from_str(&text);
                match parsed {
                    Ok(ClientMessage::Ping) => {
                        let _ = tx.try_send(ServerMessage::Pong);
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
                    Ok(ClientMessage::Kick { seat }) => {
                        let mut guard = room.lock().await;
                        guard.handle_kick(conn_id, seat);
                    }
                    Ok(ClientMessage::Rematch) => {
                        let mut guard = room.lock().await;
                        guard.handle_rematch(conn_id);
                    }
                    Ok(ClientMessage::Action(payload)) => {
                        let persisted = {
                            let mut guard = room.lock().await;
                            guard.handle_action(conn_id, payload)
                        };
                        if let Some(p) = persisted {
                            persist_match_record(&db, &p).await;
                        }
                    }
                    Ok(ClientMessage::Leave) => {
                        let (should_close, persisted) = {
                            let mut guard = room.lock().await;
                            guard.handle_leave(conn_id)
                        };
                        if let Some(p) = persisted {
                            persist_match_record(&db, &p).await;
                        }
                        if should_close {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = tx.try_send(ServerMessage::Error {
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

pub async fn persist_match_record(db: &Database, persisted: &PersistedMatch) {
    if let Err(err) = db
        .save_match_record_with_meta(
            &persisted.record,
            persisted.allow_spectators,
            persisted.step_count,
        )
        .await
    {
        tracing::error!(
            match_id = %persisted.record.id,
            room_code = %persisted.record.room_code,
            error = %err,
            "failed to save match record"
        );
    }
}
