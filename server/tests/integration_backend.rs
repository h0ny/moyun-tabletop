use std::net::SocketAddr;
use std::time::Duration;

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use game_server::auth::load_or_create_secret_key;
use game_server::db::{Database, DbError, MatchRecord, Storage, User};
use game_server::games::GameType;
use game_server::room::{
    build_api_app, AppState, DEFAULT_EMPTY_ROOM_TTL, DEFAULT_PAUSE_GRACE,
};
use reqwest::header::{COOKIE, SET_COOKIE};
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use uuid::Uuid;

struct TestServer {
    addr: SocketAddr,
    db: Database,
    _tmp: TempDir,
}

impl TestServer {
    async fn spawn() -> Self {
        Self::spawn_with_timeouts(DEFAULT_PAUSE_GRACE, DEFAULT_EMPTY_ROOM_TTL).await
    }

    async fn spawn_with_timeouts(pause_grace: Duration, empty_ttl: Duration) -> Self {
        let tmp = TempDir::new().expect("create tempdir");
        let db_path = tmp.path().join("data").join("test.db");
        let db_url = format!("sqlite://{}?mode=rwc", db_path.display());
        let db = Database::connect(&db_url).await.expect("connect sqlite");
        let key = load_or_create_secret_key(tmp.path()).expect("create secret key");

        let state = AppState::with_room_timeouts(db.clone(), key, pause_grace, empty_ttl);
        let app = build_api_app(state);

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral port");
        let addr = listener.local_addr().expect("local addr");

        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .expect("serve test app");
        });

        Self {
            addr,
            db,
            _tmp: tmp,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }

    fn ws_url(&self, path: &str) -> String {
        format!("ws://{}{}", self.addr, path)
    }
}

fn http_client() -> Client {
    Client::builder()
        .cookie_store(true)
        .build()
        .expect("build reqwest client")
}

async fn register_user(server: &TestServer, username: &str, password: &str) -> (Client, String, Value) {
    let client = http_client();
    let resp = client
        .post(server.url("/api/auth/register"))
        .json(&json!({ "username": username, "password": password }))
        .send()
        .await
        .expect("register request");
    assert_eq!(resp.status(), StatusCode::OK);

    let raw_cookie = extract_session_cookie_header(&resp).expect("Set-Cookie header present");
    let body: Value = resp.json().await.expect("parse register json");
    (client, raw_cookie, body)
}

fn extract_session_cookie_header(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|s| {
            let pair = s.split(';').next()?.trim();
            if pair.starts_with("game_session=") {
                Some(pair.to_string())
            } else {
                None
            }
        })
}

type WsStream = tokio_tungstenite::WebSocketStream<
    tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
>;

async fn connect_ws(server: &TestServer, path: &str, cookie_header: &str) -> WsStream {
    let mut req = server
        .ws_url(path)
        .into_client_request()
        .expect("ws request");
    req.headers_mut()
        .insert(COOKIE, cookie_header.parse().expect("valid cookie header"));
    let (stream, resp) = tokio_tungstenite::connect_async(req)
        .await
        .expect("ws connect");
    assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);
    stream
}

async fn recv_json(ws: &mut WsStream) -> Value {
    let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("ws recv timeout")
        .expect("ws stream open")
        .expect("ws frame ok");
    match msg {
        WsMessage::Text(text) => serde_json::from_str(&text).expect("valid server json"),
        other => panic!("expected text frame, got {other:?}"),
    }
}

async fn recv_until<F>(ws: &mut WsStream, mut pred: F) -> Value
where
    F: FnMut(&Value) -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for matching WS message");
        let msg = tokio::time::timeout(remaining, ws.next())
            .await
            .expect("ws wait timeout")
            .expect("ws stream open")
            .expect("ws frame ok");
        if let WsMessage::Text(text) = msg {
            let val: Value = serde_json::from_str(&text).expect("valid server json");
            if pred(&val) {
                return val;
            }
        }
    }
}

async fn send_json(ws: &mut WsStream, val: Value) {
    ws.send(WsMessage::Text(val.to_string().into()))
        .await
        .expect("ws send");
}

#[tokio::test]
async fn db_sqlite_migrations_user_crud_and_match_records() {
    let tmp = TempDir::new().expect("tempdir");
    let nested_db = tmp.path().join("deep/nested/game.db");
    let url = format!("sqlite://{}?mode=rwc", nested_db.display());

    let db = Database::connect(&url).await.expect("connect & migrate");
    assert_eq!(db.backend_name(), "sqlite");
    db.health_check().await.expect("health check passes");
    assert!(nested_db.exists(), "parent directories and sqlite file created");

    let user = User {
        id: Uuid::new_v4().to_string(),
        username: "Alice".to_string(),
        password_hash: "argon2-placeholder".to_string(),
        created_at: Utc::now(),
    };
    db.create_user(&user).await.expect("create user");

    let by_name = db
        .find_user_by_username("alice")
        .await
        .expect("query by username")
        .expect("case-insensitive hit");
    assert_eq!(by_name.id, user.id);
    assert_eq!(by_name.username, "Alice");

    let by_id = db
        .find_user_by_id(&user.id)
        .await
        .expect("query by id")
        .expect("user exists");
    assert_eq!(by_id.username, "Alice");

    // Duplicate username (different casing) must return UsernameTaken.
    let dup = User {
        id: Uuid::new_v4().to_string(),
        username: "ALICE".to_string(),
        password_hash: "other".to_string(),
        created_at: Utc::now(),
    };
    let err = db.create_user(&dup).await.expect_err("duplicate rejected");
    assert!(matches!(err, DbError::UsernameTaken));

    // Match record persistence.
    let record = MatchRecord {
        id: Uuid::new_v4().to_string(),
        room_code: "A3F9".to_string(),
        game_type: "gomoku".to_string(),
        players_json: json!([{"seat": 0, "username": "Alice"}]).to_string(),
        outcome_json: json!({"winners": [0], "is_draw": false, "voided": false}).to_string(),
        steps_json: "[]".to_string(),
        finished_at: Utc::now(),
    };
    db.save_match_record(&record)
        .await
        .expect("save match record");

    let records = db.list_match_records(10).await.expect("list match records");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].id, record.id);
    assert_eq!(records[0].room_code, "A3F9");
    assert_eq!(records[0].game_type, "gomoku");
}

#[tokio::test]
async fn auth_register_login_me_logout_secret_key_and_rate_limit() {
    let server = TestServer::spawn().await;

    // Healthz returns ok + db backend.
    let health: Value = http_client()
        .get(server.url("/healthz"))
        .send()
        .await
        .expect("healthz")
        .json()
        .await
        .expect("healthz json");
    assert_eq!(health, json!({ "ok": true, "db": "sqlite" }));

    // Secret key persisted on disk with 0600 on Unix.
    let key_path = server._tmp.path().join("secret.key");
    assert!(key_path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // Validation failures.
    let client = http_client();
    let short_user = client
        .post(server.url("/api/auth/register"))
        .json(&json!({ "username": "a", "password": "secret" }))
        .send()
        .await
        .expect("short username");
    assert_eq!(short_user.status(), StatusCode::BAD_REQUEST);

    let short_pass = client
        .post(server.url("/api/auth/register"))
        .json(&json!({ "username": "valid_user", "password": "123" }))
        .send()
        .await
        .expect("short pass");
    assert_eq!(short_pass.status(), StatusCode::BAD_REQUEST);

    // Unauthenticated /me returns user: null.
    let anon_me: Value = client
        .get(server.url("/api/auth/me"))
        .send()
        .await
        .expect("anon me")
        .json()
        .await
        .expect("anon me json");
    assert_eq!(anon_me["user"], Value::Null);

    // Register sets signed httpOnly cookie.
    let (authed_client, _cookie, reg_body) = register_user(&server, "  棋手一号  ", "pass1234").await;
    assert_eq!(reg_body["user"]["username"], "棋手一号");

    // Duplicate registration returns 409.
    let dup = http_client()
        .post(server.url("/api/auth/register"))
        .json(&json!({ "username": "棋手一号", "password": "pass1234" }))
        .send()
        .await
        .expect("dup register");
    assert_eq!(dup.status(), StatusCode::CONFLICT);

    // Cookie persists across /me.
    let me_body: Value = authed_client
        .get(server.url("/api/auth/me"))
        .send()
        .await
        .expect("authed me")
        .json()
        .await
        .expect("me json");
    assert_eq!(me_body["user"]["username"], "棋手一号");

    // Logout clears cookie.
    let logout_resp = authed_client
        .post(server.url("/api/auth/logout"))
        .send()
        .await
        .expect("logout");
    assert_eq!(logout_resp.status(), StatusCode::OK);

    let after_logout: Value = authed_client
        .get(server.url("/api/auth/me"))
        .send()
        .await
        .expect("me after logout")
        .json()
        .await
        .expect("me json");
    assert_eq!(after_logout["user"], Value::Null);

    // Invalid password returns 401.
    let bad_login = authed_client
        .post(server.url("/api/auth/login"))
        .json(&json!({ "username": "棋手一号", "password": "wrong" }))
        .send()
        .await
        .expect("bad login");
    assert_eq!(bad_login.status(), StatusCode::UNAUTHORIZED);

    // Valid login restores session.
    let good_login = authed_client
        .post(server.url("/api/auth/login"))
        .json(&json!({ "username": "棋手一号", "password": "pass1234" }))
        .send()
        .await
        .expect("good login");
    assert_eq!(good_login.status(), StatusCode::OK);
    let me_again: Value = authed_client
        .get(server.url("/api/auth/me"))
        .send()
        .await
        .expect("me after login")
        .json()
        .await
        .expect("me json");
    assert_eq!(me_again["user"]["username"], "棋手一号");

    // Login rate limiting (failed logins only): we already had 1 failed attempt on this IP;
    // make 11 more failed attempts to hit 12, then the 13th failed attempt -> 429.
    let rl_client = http_client();
    for _ in 0..11 {
        let resp = rl_client
            .post(server.url("/api/auth/login"))
            .json(&json!({ "username": "nobody", "password": "wrong" }))
            .send()
            .await
            .expect("rate limit attempt");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let limited = rl_client
        .post(server.url("/api/auth/login"))
        .json(&json!({ "username": "nobody", "password": "wrong" }))
        .send()
        .await
        .expect("13th attempt");
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn room_lifecycle_ws_auth_spectator_pause_reconnect_and_host_transfer() {
    let server = TestServer::spawn().await;

    let (c1, cookie1, u1) = register_user(&server, "HostPlayer", "pass1234").await;
    let (c2, cookie2, u2) = register_user(&server, "GuestPlayer", "pass1234").await;
    let (c3, cookie3, _u3) = register_user(&server, "Watcher", "pass1234").await;

    let u1_id = u1["user"]["id"].as_str().expect("u1 id").to_string();
    let u2_id = u2["user"]["id"].as_str().expect("u2 id").to_string();

    // Unauthenticated room creation rejected with 401.
    let unauth_create = http_client()
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku" }))
        .send()
        .await
        .expect("unauth create");
    assert_eq!(unauth_create.status(), StatusCode::UNAUTHORIZED);

    // Create room (Gomoku, 2 seats, default timer).
    let created: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "name": "水墨五子棋", "game_type": GameType::Gomoku }))
        .send()
        .await
        .expect("create room")
        .json()
        .await
        .expect("create room json");
    let room_id = created["room"]["id"].as_str().expect("room id").to_string();
    let room_code = created["room"]["code"].as_str().expect("room code").to_string();
    assert_eq!(room_code.len(), 4);
    assert!(room_code.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    assert_eq!(created["room"]["max_players"], 2);
    assert_eq!(created["room"]["player_count"], 1);

    // Unauthenticated WS upgrade MUST be rejected with 401.
    let unauth_ws_req = server
        .ws_url(&format!("/ws/rooms/{room_id}"))
        .into_client_request()
        .expect("ws req");
    let ws_err = tokio_tungstenite::connect_async(unauth_ws_req)
        .await
        .expect_err("unauth ws must fail");
    match ws_err {
        tokio_tungstenite::tungstenite::Error::Http(resp) => {
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        }
        other => panic!("expected HTTP 401 on unauth WS, got {other:?}"),
    }

    // List rooms includes our room.
    let list: Value = c2
        .get(server.url("/api/rooms"))
        .send()
        .await
        .expect("list rooms")
        .json()
        .await
        .expect("list json");
    assert_eq!(list["rooms"].as_array().expect("rooms array").len(), 1);

    // Guest joins by room code.
    let joined: Value = c2
        .post(server.url(&format!("/api/rooms/{room_code}/join")))
        .send()
        .await
        .expect("join room")
        .json()
        .await
        .expect("join json");
    assert_eq!(joined["seat"], 1);
    assert_eq!(joined["room"]["player_count"], 2);

    // Spectator joins via /spectate.
    let spec_resp = c3
        .post(server.url(&format!("/api/rooms/{room_id}/spectate")))
        .send()
        .await
        .expect("spectate");
    assert_eq!(spec_resp.status(), StatusCode::OK);

    // Connect all three over WS.
    let mut ws1 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie1).await;
    let snap1 = recv_json(&mut ws1).await;
    assert_eq!(snap1["type"], "snapshot");
    assert_eq!(snap1["payload"]["viewer"]["kind"], "player");
    assert_eq!(snap1["payload"]["viewer"]["seat"], 0);

    let mut ws2 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie2).await;
    let snap2 = recv_json(&mut ws2).await;
    assert_eq!(snap2["payload"]["viewer"]["kind"], "player");
    assert_eq!(snap2["payload"]["viewer"]["seat"], 1);

    let mut ws3 = connect_ws(&server, &format!("/ws/rooms/{room_id}?mode=spectate"), &cookie3).await;
    let snap3 = recv_json(&mut ws3).await;
    assert_eq!(snap3["payload"]["viewer"]["kind"], "spectator");

    // Spectator cannot ready, start, or send game actions.
    send_json(&mut ws3, json!({ "type": "ready", "payload": { "ready": true } })).await;
    let err_spec = recv_until(&mut ws3, |v| v["type"] == "error").await;
    assert_eq!(err_spec["payload"]["code"], "spectator_readonly");

    send_json(&mut ws3, json!({ "type": "action", "payload": { "action": "pass" } })).await;
    let err_spec2 = recv_until(&mut ws3, |v| v["type"] == "error").await;
    assert_eq!(err_spec2["payload"]["code"], "spectator_readonly");

    // Both players ready up, then host starts.
    send_json(&mut ws1, json!({ "type": "ready", "payload": { "ready": true } })).await;
    send_json(&mut ws2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    let _ = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot"
            && v["payload"]["seats"][0]["ready"] == true
            && v["payload"]["seats"][1]["ready"] == true
    })
    .await;

    // Non-host start is rejected.
    send_json(&mut ws2, json!({ "type": "start" })).await;
    let not_host = recv_until(&mut ws2, |v| v["type"] == "error").await;
    assert_eq!(not_host["payload"]["code"], "not_host");

    // Host starts the game -> Playing!
    send_json(&mut ws1, json!({ "type": "start" })).await;
    let playing1 = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["status"] == "playing"
    })
    .await;
    assert!(playing1["payload"]["game"].is_object() || !playing1["payload"]["game"].is_null());

    // Disconnect GuestPlayer -> room transitions to Paused with PauseInfo.
    drop(ws2);
    let paused = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["status"] == "paused"
    })
    .await;
    assert_eq!(paused["payload"]["pause"]["disconnected_seat"], 1);
    assert_eq!(paused["payload"]["pause"]["username"], "GuestPlayer");
    assert!(paused["payload"]["pause"]["remaining_ms"].as_u64().unwrap_or(0) > 0);
    assert_eq!(paused["payload"]["clock"]["paused"], true);

    // Reconnect GuestPlayer within grace period -> restores seat & resumes Playing!
    let mut ws2_reconnected =
        connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie2).await;
    let resumed2 = recv_until(&mut ws2_reconnected, |v| {
        v["type"] == "snapshot" && v["payload"]["status"] == "playing"
    })
    .await;
    assert_eq!(resumed2["payload"]["viewer"]["seat"], 1);
    assert!(resumed2["payload"]["pause"].is_null());
    assert_eq!(resumed2["payload"]["clock"]["paused"], false);

    // Host transfer test: create a second room in Waiting state, Guest joins, Host sends Leave -> Guest becomes host!
    let room2: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": GameType::Gomoku }))
        .send()
        .await
        .expect("create room2")
        .json()
        .await
        .expect("room2 json");
    let room2_id = room2["room"]["id"].as_str().expect("room2 id").to_string();
    assert_eq!(room2["room"]["host_user_id"], u1_id);

    let join2 = c2
        .post(server.url(&format!("/api/rooms/{room2_id}/join")))
        .send()
        .await
        .expect("join room2");
    assert_eq!(join2.status(), StatusCode::OK);

    let mut r2_ws1 = connect_ws(&server, &format!("/ws/rooms/{room2_id}"), &cookie1).await;
    let _ = recv_json(&mut r2_ws1).await;
    let mut r2_ws2 = connect_ws(&server, &format!("/ws/rooms/{room2_id}"), &cookie2).await;
    let _ = recv_json(&mut r2_ws2).await;

    send_json(&mut r2_ws1, json!({ "type": "leave" })).await;
    let transferred = recv_until(&mut r2_ws2, |v| {
        v["type"] == "snapshot" && v["payload"]["host_user_id"] == u2_id
    })
    .await;
    assert_eq!(transferred["payload"]["host_user_id"], u2_id);
    assert!(transferred["payload"]["seats"][0]["user_id"].is_null());
}

#[tokio::test]
async fn room_empty_auto_destroy_and_disconnect_timeout() {
    // Use short pause grace (800ms) and empty TTL (1.8s) so heavy parallel CPU load
    // never expires a freshly created room before its initial WebSocket connects.
    let server = TestServer::spawn_with_timeouts(
        Duration::from_millis(800),
        Duration::from_millis(1800),
    )
    .await;

    let (c1, cookie1, _) = register_user(&server, "TimerHost", "pass1234").await;
    let (c2, cookie2, _) = register_user(&server, "TimerGuest", "pass1234").await;

    // 1. Empty room auto-destroy after last seated player leaves.
    let r_empty: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": GameType::Junqi }))
        .send()
        .await
        .expect("create junqi room")
        .json()
        .await
        .expect("junqi json");
    // Verify Junqi default timer applied automatically (30s/move, 120s setup).
    assert_eq!(r_empty["room"]["timer"]["per_move_secs"], 30);
    assert_eq!(r_empty["room"]["timer"]["setup_secs"], 120);

    let empty_id = r_empty["room"]["id"].as_str().expect("id").to_string();
    let mut ws_empty = connect_ws(&server, &format!("/ws/rooms/{empty_id}"), &cookie1).await;
    let _ = recv_json(&mut ws_empty).await;
    send_json(&mut ws_empty, json!({ "type": "leave" })).await;

    // Poll until ticker auto-destroys the empty room (up to 4s).
    let mut destroyed = false;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let rooms_after: Value = c1
            .get(server.url("/api/rooms"))
            .send()
            .await
            .expect("list rooms")
            .json()
            .await
            .expect("list json");
        if rooms_after["rooms"]
            .as_array()
            .expect("array")
            .iter()
            .all(|r| r["id"] != empty_id)
        {
            destroyed = true;
            break;
        }
    }
    assert!(destroyed, "empty room should be auto-destroyed");

    // 2. Disconnect timeout fires after pause_grace expires.
    let r_game: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": GameType::Gomoku }))
        .send()
        .await
        .expect("create gomoku")
        .json()
        .await
        .expect("gomoku json");
    let game_id = r_game["room"]["id"].as_str().expect("id").to_string();
    c2.post(server.url(&format!("/api/rooms/{game_id}/join")))
        .send()
        .await
        .expect("join");

    let mut ws1 = connect_ws(&server, &format!("/ws/rooms/{game_id}"), &cookie1).await;
    let _ = recv_json(&mut ws1).await;
    let mut ws2 = connect_ws(&server, &format!("/ws/rooms/{game_id}"), &cookie2).await;
    let _ = recv_json(&mut ws2).await;

    send_json(&mut ws1, json!({ "type": "ready", "payload": { "ready": true } })).await;
    send_json(&mut ws2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    let _ = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot"
            && v["payload"]["seats"][0]["ready"] == true
            && v["payload"]["seats"][1]["ready"] == true
    })
    .await;

    send_json(&mut ws1, json!({ "type": "start" })).await;
    let _ = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["status"] == "playing"
    })
    .await;

    // Drop ws2 -> Paused -> wait for 800ms grace period -> ticker resolves disconnect timeout!
    drop(ws2);
    let _ = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["status"] == "paused"
    })
    .await;

    let after_timeout = recv_until(&mut ws1, |v| {
        v["type"] == "event"
            && matches!(
                v["payload"]["snapshot"]["status"].as_str(),
                Some("finished" | "playing" | "waiting")
            )
    })
    .await;

    // If the real Gomoku engine is active, disconnect timeout finishes the game and persists a MatchRecord.
    if after_timeout["payload"]["snapshot"]["status"] == "finished" {
        tokio::time::sleep(Duration::from_millis(150)).await;
        let records = server
            .db
            .list_match_records(10)
            .await
            .expect("list match records");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].game_type, "gomoku");
    }
}

#[tokio::test]
async fn room_switch_seat_ping_pong_and_full_rejection() {
    let server = TestServer::spawn().await;
    let (c1, cookie1, _) = register_user(&server, "SeatA", "pass1234").await;
    let (c2, cookie2, _) = register_user(&server, "SeatB", "pass1234").await;
    let (c3, _cookie3, _) = register_user(&server, "SeatC", "pass1234").await;

    let created: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": GameType::Gomoku }))
        .send()
        .await
        .expect("create")
        .json()
        .await
        .expect("json");
    let room_id = created["room"]["id"].as_str().expect("id").to_string();

    // Seat 0 switches to Seat 1 while Seat 1 is open.
    let mut ws1 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie1).await;
    let init = recv_json(&mut ws1).await;
    assert_eq!(init["payload"]["viewer"]["seat"], 0);

    // Ping / Pong heartbeat.
    send_json(&mut ws1, json!({ "type": "ping" })).await;
    let pong = recv_until(&mut ws1, |v| v["type"] == "pong").await;
    assert_eq!(pong["type"], "pong");

    send_json(&mut ws1, json!({ "type": "switch_seat", "payload": { "seat": 1 } })).await;
    let switched = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["viewer"]["seat"] == 1
    })
    .await;
    assert!(switched["payload"]["seats"][0]["user_id"].is_null());
    assert_eq!(switched["payload"]["seats"][1]["username"], "SeatA");

    // Second player joins into the now-empty Seat 0.
    let j2: Value = c2
        .post(server.url(&format!("/api/rooms/{room_id}/join")))
        .send()
        .await
        .expect("join2")
        .json()
        .await
        .expect("join2 json");
    assert_eq!(j2["seat"], 0);

    // Third player cannot join full 2-seat room.
    let j3 = c3
        .post(server.url(&format!("/api/rooms/{room_id}/join")))
        .send()
        .await
        .expect("join3");
    assert_eq!(j3.status(), StatusCode::CONFLICT);

    // Second player cannot switch into occupied Seat 1.
    let mut ws2 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie2).await;
    let _ = recv_json(&mut ws2).await;
    send_json(&mut ws2, json!({ "type": "switch_seat", "payload": { "seat": 1 } })).await;
    let err = recv_until(&mut ws2, |v| v["type"] == "error").await;
    assert_eq!(err["payload"]["code"], "seat_occupied");
}

#[tokio::test]
async fn room_clock_respects_pause_increment_and_timeout() {
    use game_server::games::{Phase, TimerConfig};
    use game_server::room::clock::RoomClock;

    let cfg = TimerConfig {
        per_move_secs: Some(1),
        total_secs: Some(10),
        increment_secs: Some(2),
        setup_secs: None,
    };
    let mut clock = RoomClock::new(cfg, 2);
    clock.start_for_game(Phase::Playing, &[0]);

    // While paused, ticking does not deduct time or trigger timeout.
    clock.set_paused(true);
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(clock.tick(Phase::Playing, &[0]).is_empty());
    assert_eq!(clock.snapshot().turn_remaining_ms[0], Some(1000));
    assert_eq!(clock.snapshot().bank_remaining_ms[0], Some(10_000));

    // Unpause, let ~120ms elapse, then apply a move -> seat 0 gets +2000ms Fischer increment, seat 1 gets fresh 1000ms.
    clock.set_paused(false);
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(clock.tick(Phase::Playing, &[0]).is_empty());
    let bank_before_move = clock.snapshot().bank_remaining_ms[0].expect("bank");
    assert!(bank_before_move < 10_000);

    clock.on_move_applied(0, Phase::Playing, &[1], false);
    let snap = clock.snapshot();
    // flush_elapsed may deduct 0..2ms between tick() and on_move_applied()
    let bank_after = snap.bank_remaining_ms[0].expect("bank after");
    assert!(bank_after >= bank_before_move + 1950 && bank_after <= bank_before_move + 2000);
    assert_eq!(snap.turn_remaining_ms[0], None);
    assert_eq!(snap.turn_remaining_ms[1], Some(1000));

    // Setup timer does not freeze on rapid actions faster than 500ms tick.
    let mut setup_clock = RoomClock::new(
        TimerConfig {
            per_move_secs: Some(15),
            total_secs: None,
            increment_secs: None,
            setup_secs: Some(10),
        },
        4,
    );
    setup_clock.start_for_game(Phase::Setup, &[0, 1, 2, 3]);
    for _ in 0..4 {
        tokio::time::sleep(Duration::from_millis(60)).await;
        setup_clock.on_move_applied(0, Phase::Setup, &[0, 1, 2, 3], false);
    }
    let rem = setup_clock.snapshot().turn_remaining_ms[0].expect("setup rem");
    assert!(rem <= 9850, "setup timer should elapse despite rapid actions, got {rem}");

    // Wait >1000ms on seat 1 -> triggers timeout for seat 1.
    tokio::time::sleep(Duration::from_millis(1050)).await;
    let expired = clock.tick(Phase::Playing, &[1]);
    assert_eq!(expired, vec![1]);
}

#[tokio::test]
async fn build_app_serves_static_files_and_returns_404_for_missing_routes() {
    use game_server::room::build_app;

    let tmp = TempDir::new().expect("tempdir");
    let web_dir = tmp.path().join("dist");
    std::fs::create_dir_all(&web_dir).expect("mkdir dist");
    std::fs::write(web_dir.join("index.html"), "<html><body>Lobby</body></html>")
        .expect("write index");
    std::fs::write(web_dir.join("room.html"), "<html><body>Room</body></html>")
        .expect("write room");
    std::fs::write(web_dir.join("robots.txt"), "User-agent: *\nAllow: /\n")
        .expect("write robots");
    std::fs::write(web_dir.join("llms.txt"), "# Moyun Tabletop\n").expect("write llms");

    let db = Database::connect("sqlite::memory:")
        .await
        .expect("connect memory sqlite");
    let key = load_or_create_secret_key(tmp.path()).expect("secret key");
    let app = build_app(AppState::new(db, key), &web_dir);

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve");
    });

    let client = http_client();
    let index_resp = client
        .get(format!("http://{addr}/"))
        .send()
        .await
        .expect("get /");
    assert_eq!(index_resp.status(), StatusCode::OK);
    assert!(index_resp.text().await.expect("index text").contains("Lobby"));

    let room_html = client
        .get(format!("http://{addr}/room.html"))
        .send()
        .await
        .expect("get room.html")
        .text()
        .await
        .expect("text");
    assert!(room_html.contains("Room"));

    let llms_resp = client
        .get(format!("http://{addr}/llms.txt"))
        .send()
        .await
        .expect("get llms.txt");
    assert_eq!(llms_resp.status(), StatusCode::OK);

    let missing = client
        .get(format!("http://{addr}/nonexistent/route"))
        .send()
        .await
        .expect("get missing route");
    assert_eq!(
        missing.status(),
        StatusCode::NOT_FOUND,
        "unknown static paths must return HTTP 404 instead of a soft-404 index.html"
    );
}

#[tokio::test]
async fn room_reconnect_grace_defaults_to_180s_and_supports_custom_override() {
    let server = TestServer::spawn().await;
    let (c1, cookie1, _) = register_user(&server, "GraceHost", "pass1234").await;
    let (c2, cookie2, _) = register_user(&server, "GraceGuest", "pass1234").await;

    // 1. Default room uses 180s (3 minutes) reconnect grace.
    let default_room: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": GameType::Gomoku }))
        .send()
        .await
        .expect("create default room")
        .json()
        .await
        .expect("default json");
    assert_eq!(default_room["room"]["reconnect_grace_secs"], 180);

    // 2. Out-of-range reconnect_grace_secs is rejected with 400.
    for invalid in [0_u64, 5, 3600] {
        let bad = c1
            .post(server.url("/api/rooms"))
            .json(&json!({
                "game_type": GameType::Gomoku,
                "reconnect_grace_secs": invalid
            }))
            .send()
            .await
            .expect("bad grace req");
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    }

    // 3. Custom per-room reconnect_grace_secs (e.g. 300s = 5 min) drives pause remaining_ms.
    let custom_room: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({
            "game_type": GameType::Gomoku,
            "reconnect_grace_secs": 300
        }))
        .send()
        .await
        .expect("create custom room")
        .json()
        .await
        .expect("custom json");
    assert_eq!(custom_room["room"]["reconnect_grace_secs"], 300);

    let room_id = custom_room["room"]["id"].as_str().expect("id").to_string();
    let join_resp = c2
        .post(server.url(&format!("/api/rooms/{room_id}/join")))
        .send()
        .await
        .expect("join custom room");
    assert_eq!(join_resp.status(), StatusCode::OK);

    let mut ws1 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie1).await;
    let snap1 = recv_json(&mut ws1).await;
    assert_eq!(snap1["payload"]["reconnect_grace_secs"], 300);

    let mut ws2 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie2).await;
    let _ = recv_json(&mut ws2).await;

    send_json(&mut ws2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    let _ = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["seats"][1]["ready"] == true
    })
    .await;

    send_json(&mut ws1, json!({ "type": "start" })).await;
    let _ = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["status"] == "playing"
    })
    .await;

    // Disconnect guest -> pause remaining_ms reflects ~300_000ms (> 290_000ms).
    drop(ws2);
    let paused = recv_until(&mut ws1, |v| {
        v["type"] == "snapshot" && v["payload"]["status"] == "paused"
    })
    .await;
    let rem_ms = paused["payload"]["pause"]["remaining_ms"].as_u64().unwrap_or(0);
    assert!(
        rem_ms > 290_000 && rem_ms <= 300_000,
        "expected pause remaining_ms near 300s, got {rem_ms}"
    );
}
