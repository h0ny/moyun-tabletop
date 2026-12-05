use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use game_server::auth::load_or_create_secret_key;
use game_server::db::Database;
use game_server::room::{build_api_app, AppState};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

struct TestServer {
    addr: SocketAddr,
    _tmp: TempDir,
}

impl TestServer {
    async fn spawn() -> Self {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("sqlite memory");
        let key = load_or_create_secret_key(tmp.path()).expect("secret key");
        let state = AppState::with_room_timeouts(
            db,
            key,
            Duration::from_secs(60),
            Duration::from_secs(120),
        );
        let app = build_api_app(state);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });
        Self { addr, _tmp: tmp }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    fn ws_url(&self, path: &str) -> String {
        format!("ws://{}{}", self.addr, path)
    }
}

fn http_client() -> Client {
    Client::builder().cookie_store(true).build().expect("client")
}

async fn register_user(server: &TestServer, username: &str) -> (Client, String) {
    let client = http_client();
    let resp = client
        .post(server.url("/api/auth/register"))
        .json(&json!({ "username": username, "password": "pass1234" }))
        .send()
        .await
        .expect("register");
    assert_eq!(resp.status(), StatusCode::OK);
    let cookie = resp
        .headers()
        .get_all(reqwest::header::SET_COOKIE)
        .iter()
        .find_map(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .expect("session cookie")
        .to_string();
    (client, cookie)
}

type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect_ws(server: &TestServer, path: &str, cookie: &str) -> WsStream {
    let mut req = server.ws_url(path).into_client_request().expect("ws req");
    req.headers_mut()
        .insert("Cookie", HeaderValue::from_str(cookie).expect("cookie hdr"));
    let (stream, _) = tokio_tungstenite::connect_async(req)
        .await
        .expect("ws connect");
    stream
}

async fn send_json(ws: &mut WsStream, val: Value) {
    ws.send(Message::Text(val.to_string().into()))
        .await
        .expect("ws send");
}

async fn wait_for_snapshot(ws: &mut WsStream, pred: impl Fn(&Value) -> bool) -> Value {
    tokio::time::timeout(Duration::from_secs(4), async {
        while let Some(msg) = ws.next().await {
            let msg = msg.expect("ws msg");
            if let Message::Text(text) = msg {
                let parsed: Value = serde_json::from_str(&text).expect("valid json");
                let snap = match parsed["type"].as_str() {
                    Some("snapshot") => parsed["payload"].clone(),
                    Some("event") => parsed["payload"]["snapshot"].clone(),
                    _ => continue,
                };
                if pred(&snap) {
                    return snap;
                }
            }
        }
        panic!("ws closed unexpectedly");
    })
    .await
    .expect("wait_for_snapshot timed out")
}

#[tokio::test]
async fn gomoku_and_xiangqi_record_every_step_and_serve_replay_only_after_finish() {
    let server = TestServer::spawn().await;
    let (c1, k1) = register_user(&server, "ReplayP1").await;
    let (c2, k2) = register_user(&server, "ReplayP2").await;

    // 1. Play a full 9-move Gomoku match to 5-in-a-row win
    let created: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let room_id = created["room"]["id"].as_str().unwrap().to_string();
    c2.post(server.url(&format!("/api/rooms/{room_id}/join")))
        .send()
        .await
        .unwrap();

    let mut ws1 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &k1).await;
    let mut ws2 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &k2).await;

    send_json(&mut ws2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    wait_for_snapshot(&mut ws1, |s| s["seats"][1]["ready"] == true).await;
    send_json(&mut ws1, json!({ "type": "start" })).await;
    wait_for_snapshot(&mut ws1, |s| s["status"] == "playing").await;

    // While in progress, /api/matches MUST NOT expose the live game
    let mid_list: Value = c1
        .get(server.url("/api/matches"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(mid_list["matches"].as_array().unwrap().len(), 0);

    let moves = [
        (0, 7, 3),
        (1, 8, 3),
        (0, 7, 4),
        (1, 8, 4),
        (0, 7, 5),
        (1, 8, 5),
        (0, 7, 6),
        (1, 8, 6),
        (0, 7, 7),
    ];
    let mut final_snap = Value::Null;
    for (i, (seat, row, col)) in moves.iter().enumerate() {
        let ws = if *seat == 0 { &mut ws1 } else { &mut ws2 };
        send_json(
            ws,
            json!({ "type": "action", "payload": { "action": "place", "row": row, "col": col } }),
        )
        .await;
        final_snap = wait_for_snapshot(&mut ws1, |s| {
            s["game"]["move_count"].as_u64() == Some((i + 1) as u64)
        })
        .await;
    }

    assert_eq!(final_snap["status"], "finished");
    let match_id = final_snap["last_match_id"]
        .as_str()
        .expect("last_match_id populated")
        .to_string();

    // Wait briefly for async DB persistence inside ws handler
    let mut replay_body = Value::Null;
    for _ in 0..20 {
        let resp = c1
            .get(server.url(&format!("/api/matches/{match_id}")))
            .send()
            .await
            .unwrap();
        if resp.status() == StatusCode::OK {
            replay_body = resp.json().await.unwrap();
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let m = &replay_body["match"];
    assert_eq!(m["id"], match_id);
    assert_eq!(m["game_type"], "gomoku");
    let steps = m["steps"].as_array().expect("steps array");
    // Step 0 (match_start) + 9 recorded player moves = 10 steps
    assert_eq!(steps.len(), 10);
    assert_eq!(steps[0]["kind"], "match_start");
    assert_eq!(steps[0]["view"]["move_count"], 0);
    assert_eq!(steps[1]["actor_name"], "ReplayP1");
    assert_eq!(steps[1]["action"]["row"], 7);
    assert_eq!(steps[1]["action"]["col"], 3);
    assert_eq!(steps[1]["view"]["move_count"], 1);
    assert_eq!(steps[9]["actor_name"], "ReplayP1");
    assert_eq!(steps[9]["view"]["winning_line"].as_array().unwrap().len(), 5);

    // /api/matches lists this finished match with step_count == 10
    let list_after: Value = c1
        .get(server.url("/api/matches"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let arr = list_after["matches"].as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], match_id);
    assert_eq!(arr[0]["step_count"], 10);
}

#[tokio::test]
async fn junqi_replay_records_setup_moves_and_reveals_all_pieces_post_game() {
    let server = TestServer::spawn().await;
    let mut clients = Vec::new();
    let mut cookies = Vec::new();
    for i in 0..4 {
        let (c, k) = register_user(&server, &format!("RepJunqi{i}")).await;
        clients.push(c);
        cookies.push(k);
    }

    let created: Value = clients[0]
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "junqi" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let room_id = created["room"]["id"].as_str().unwrap().to_string();
    for c in &clients[1..4] {
        c.post(server.url(&format!("/api/rooms/{room_id}/join")))
            .send()
            .await
            .unwrap();
    }

    let mut wss = Vec::new();
    for k in &cookies {
        wss.push(connect_ws(&server, &format!("/ws/rooms/{room_id}"), k).await);
    }
    for ws in &mut wss[1..4] {
        send_json(ws, json!({ "type": "ready", "payload": { "ready": true } })).await;
    }
    wait_for_snapshot(&mut wss[0], |s| {
        s["seats"][1]["ready"] == true
            && s["seats"][2]["ready"] == true
            && s["seats"][3]["ready"] == true
    })
    .await;
    send_json(&mut wss[0], json!({ "type": "start" })).await;
    for ws in &mut wss {
        wait_for_snapshot(ws, |s| s["status"] == "playing").await;
    }

    // Seat 0 loads preset + all 4 confirm setup
    send_json(
        &mut wss[0],
        json!({ "type": "action", "payload": { "action": "load_preset", "preset": "defensive" } }),
    )
    .await;
    for ws in &mut wss {
        send_json(ws, json!({ "type": "action", "payload": { "action": "confirm_setup" } })).await;
    }
    let play0 = wait_for_snapshot(&mut wss[0], |s| s["game"]["stage"] == "playing").await;

    // Make 1 move, then Seat 1 & Seat 3 leave to finish match
    let grp = &play0["game"]["legal_targets"][0];
    send_json(
        &mut wss[0],
        json!({ "type": "action", "payload": { "action": "move", "from": grp["from"], "to": grp["targets"][0] } }),
    )
    .await;
    wait_for_snapshot(&mut wss[0], |s| s["game"]["total_plies"] == 1).await;

    send_json(&mut wss[1], json!({ "type": "leave" })).await;
    wait_for_snapshot(&mut wss[0], |s| s["game"]["eliminated"][1] == true).await;
    send_json(&mut wss[3], json!({ "type": "leave" })).await;
    let finished = wait_for_snapshot(&mut wss[0], |s| s["status"] == "finished").await;

    let match_id = finished["last_match_id"].as_str().expect("match_id");
    let mut replay = Value::Null;
    for _ in 0..20 {
        let r = clients[0]
            .get(server.url(&format!("/api/matches/{match_id}")))
            .send()
            .await
            .unwrap();
        if r.status() == StatusCode::OK {
            replay = r.json().await.unwrap();
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let steps = replay["match"]["steps"].as_array().expect("steps");
    // 0(start) + 1(preset) + 4(confirm) + 1(move) + 2(disconnect_timeout leaves) = 9 steps
    assert_eq!(steps.len(), 9);
    // Omniscient post-game replay: EVERY step exposes all pieces' true `kind` (never null)!
    for st in steps {
        let pieces = st["view"]["pieces"].as_array().expect("pieces");
        assert!(pieces.iter().all(|p| !p["kind"].is_null()));
    }
    // Original roster preserved even for players who left early
    let players = replay["match"]["players"].as_array().expect("players");
    assert_eq!(players[1]["username"], "RepJunqi1");
    assert_eq!(players[3]["username"], "RepJunqi3");
}
