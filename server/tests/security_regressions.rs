use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use game_server::auth::{load_or_create_secret_key, LoginRateLimiter};
use game_server::db::{Database, DbError, User};
use game_server::games::junqi::{JunqiAction, JunqiGame, PieceKind, Preset};
use game_server::games::junqi2::Junqi2Game;
use game_server::games::gomoku::{GomokuAction, GomokuGame};
use game_server::games::{Game, Phase, Viewer};
use game_server::room::{build_api_app, AppState, MAX_ROOMS_PER_HOST};
use reqwest::header::HeaderValue;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

struct TestServer {
    addr: SocketAddr,
    _tmp: TempDir,
}

impl TestServer {
    async fn spawn() -> Self {
        Self::spawn_with_timeouts(Duration::from_secs(60), Duration::from_secs(120)).await
    }

    async fn spawn_with_timeouts(pause_grace: Duration, empty_ttl: Duration) -> Self {
        let tmp = TempDir::new().expect("tempdir");
        let db = Database::connect("sqlite::memory:")
            .await
            .expect("sqlite memory");
        let key = load_or_create_secret_key(tmp.path()).expect("secret key");
        let state = AppState::with_room_timeouts(db, key, pause_grace, empty_ttl);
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

async fn recv_json(ws: &mut WsStream) -> Value {
    tokio::time::timeout(Duration::from_secs(4), async {
        while let Some(msg) = ws.next().await {
            let msg = msg.expect("ws msg");
            if let Message::Text(text) = msg {
                return serde_json::from_str(&text).expect("valid json");
            }
        }
        panic!("ws closed unexpectedly");
    })
    .await
    .expect("ws recv timeout")
}

async fn wait_for_snapshot(ws: &mut WsStream, pred: impl Fn(&Value) -> bool) -> Value {
    tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let msg = recv_json(ws).await;
            let snap = match msg["type"].as_str() {
                Some("snapshot") => msg["payload"].clone(),
                Some("event") => msg["payload"]["snapshot"].clone(),
                _ => continue,
            };
            if pred(&snap) {
                return snap;
            }
        }
    })
    .await
    .expect("wait_for_snapshot timed out")
}

#[tokio::test]
async fn username_rejects_html_and_xss_characters() {
    let server = TestServer::spawn().await;
    let client = http_client();

    for bad_name in [
        "<script>alert(1)</script>",
        "alice<img src=x>",
        "bob\"onclick=1",
        "carol'or'1=1",
        "dan/admin",
        "eve\\root",
        "frank&amp",
        "grace\nbad",
    ] {
        let resp = client
            .post(server.url("/api/auth/register"))
            .json(&json!({ "username": bad_name, "password": "pass1234" }))
            .send()
            .await
            .expect("register request");
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "username `{bad_name}` must be rejected"
        );
    }

    let ok_resp = client
        .post(server.url("/api/auth/register"))
        .json(&json!({ "username": "墨韵_Player-1", "password": "pass1234" }))
        .send()
        .await
        .expect("valid register");
    assert_eq!(ok_resp.status(), StatusCode::OK);
}

#[test]
fn junqi2_setup_events_hide_swapped_nodes_and_preset_names() {
    let mut game = Junqi2Game::new();
    let own_view = game.view(Viewer::Player { seat: 0 });
    let swappable: Vec<u16> = own_view
        .pieces
        .iter()
        .filter(|p| {
            p.seat == 0
                && !matches!(
                    p.kind,
                    Some(PieceKind::Flag | PieceKind::Mine | PieceKind::Bomb)
                )
        })
        .map(|p| p.node_id)
        .collect();
    assert!(swappable.len() >= 2);

    let swap_events = game
        .apply(
            0,
            JunqiAction::SwapSetup {
                node_a: swappable[0],
                node_b: swappable[1],
            },
        )
        .expect("swap setup");
    assert_eq!(swap_events.len(), 1);
    assert_eq!(swap_events[0].kind, "setup_updated");
    assert_eq!(swap_events[0].payload, json!({ "seat": 0 }));

    let preset_events = game
        .apply(
            0,
            JunqiAction::LoadPreset {
                preset: Preset::Aggressive,
            },
        )
        .expect("load preset");
    assert_eq!(preset_events.len(), 1);
    assert_eq!(preset_events[0].kind, "setup_updated");
    assert_eq!(preset_events[0].payload, json!({ "seat": 0 }));
}

#[test]
fn junqi_and_junqi2_mask_opponent_piece_ids_during_setup() {
    // Verify 4-player Junqi setup ID masking
    let mut jq4 = JunqiGame::new();
    let p0_setup = jq4.view(Viewer::Player { seat: 0 });
    let p0_nodes: Vec<u16> = p0_setup
        .pieces
        .iter()
        .filter(|p| {
            p.seat == 0
                && !matches!(
                    p.kind,
                    Some(PieceKind::Flag | PieceKind::Mine | PieceKind::Bomb)
                )
        })
        .map(|p| p.node_id)
        .collect();
    let before_p1 = jq4.view(Viewer::Player { seat: 1 });
    let before_id_a = before_p1
        .pieces
        .iter()
        .find(|p| p.node_id == p0_nodes[0])
        .expect("node_a")
        .id;
    let before_id_b = before_p1
        .pieces
        .iter()
        .find(|p| p.node_id == p0_nodes[1])
        .expect("node_b")
        .id;
    assert_eq!(before_id_a, 1000 + p0_nodes[0]);
    assert_eq!(before_id_b, 1000 + p0_nodes[1]);

    jq4.apply(
        0,
        JunqiAction::SwapSetup {
            node_a: p0_nodes[0],
            node_b: p0_nodes[1],
        },
    )
    .expect("jq4 swap");

    let after_p1 = jq4.view(Viewer::Player { seat: 1 });
    assert_eq!(
        after_p1
            .pieces
            .iter()
            .find(|p| p.node_id == p0_nodes[0])
            .expect("node_a after")
            .id,
        1000 + p0_nodes[0]
    );
    assert_eq!(
        after_p1
            .pieces
            .iter()
            .find(|p| p.node_id == p0_nodes[1])
            .expect("node_b after")
            .id,
        1000 + p0_nodes[1]
    );
    let spec_ids: HashSet<u16> = jq4
        .view(Viewer::Spectator)
        .pieces
        .iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(spec_ids.len(), 100);
    assert!(spec_ids.iter().all(|&id| id >= 1000));

    // Verify 2-player Junqi2 setup ID masking + real shuffled IDs in Playing
    let mut jq2 = Junqi2Game::new();
    let own2 = jq2.view(Viewer::Player { seat: 0 });
    let nodes2: Vec<u16> = own2
        .pieces
        .iter()
        .filter(|p| {
            p.seat == 0
                && !matches!(
                    p.kind,
                    Some(PieceKind::Flag | PieceKind::Mine | PieceKind::Bomb)
                )
        })
        .map(|p| p.node_id)
        .collect();
    jq2.apply(
        0,
        JunqiAction::SwapSetup {
            node_a: nodes2[0],
            node_b: nodes2[1],
        },
    )
    .expect("jq2 swap");
    let opp2 = jq2.view(Viewer::Player { seat: 1 });
    assert!(opp2
        .pieces
        .iter()
        .filter(|p| p.seat == 0)
        .all(|p| p.id == 1000 + p.node_id));

    jq2.apply(0, JunqiAction::ConfirmSetup).expect("p0 confirm");
    jq2.apply(1, JunqiAction::ConfirmSetup).expect("p1 confirm");
    assert_eq!(jq2.phase(), Phase::Playing);
    let playing_opp2 = jq2.view(Viewer::Player { seat: 1 });
    assert!(playing_opp2
        .pieces
        .iter()
        .filter(|p| p.seat == 0)
        .all(|p| p.id < 1000));
}

#[tokio::test]
async fn unauthenticated_requests_cannot_read_rooms_or_replays() {
    let server = TestServer::spawn().await;
    let anon = http_client();

    for path in ["/api/rooms", "/api/matches", "/api/matches/nonexistent-id"] {
        let resp = anon.get(server.url(path)).send().await.expect("anon get");
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "anonymous access to {path} must require authentication"
        );
    }
}

#[tokio::test]
async fn private_room_hides_active_listing_and_restricts_replay_to_participants() {
    let server = TestServer::spawn().await;
    let (alice, alice_cookie) = register_user(&server, "priv_alice").await;
    let (bob, bob_cookie) = register_user(&server, "priv_bob").await;
    let (carol, _) = register_user(&server, "priv_carol").await;

    let created: Value = alice
        .post(server.url("/api/rooms"))
        .json(&json!({
            "game_type": "gomoku",
            "name": "Private Match",
            "allow_spectators": false
        }))
        .send()
        .await
        .expect("create room")
        .json()
        .await
        .expect("create json");
    let room_id = created["room"]["id"].as_str().expect("room id").to_string();

    // Waiting room is still visible so Bob can find and join it
    let carol_waiting: Value = carol
        .get(server.url("/api/rooms"))
        .send()
        .await
        .expect("carol rooms")
        .json()
        .await
        .expect("rooms json");
    assert!(carol_waiting["rooms"]
        .as_array()
        .expect("arr")
        .iter()
        .any(|r| r["id"].as_str() == Some(room_id.as_str())));

    let join_resp = bob
        .post(server.url(&format!("/api/rooms/{room_id}/join")))
        .send()
        .await
        .expect("bob join");
    assert_eq!(join_resp.status(), StatusCode::OK);

    let mut ws_a = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &alice_cookie).await;
    let mut ws_b = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &bob_cookie).await;
    let _ = wait_for_snapshot(&mut ws_a, |s| s["status"] == "waiting").await;
    let _ = wait_for_snapshot(&mut ws_b, |s| s["status"] == "waiting").await;

    send_json(&mut ws_b, json!({ "type": "ready", "payload": { "ready": true } })).await;
    let _ = wait_for_snapshot(&mut ws_a, |s| s["seats"][1]["ready"] == true).await;
    send_json(&mut ws_a, json!({ "type": "start" })).await;
    let _ = wait_for_snapshot(&mut ws_a, |s| s["status"] == "playing").await;

    // Non-participant Carol must no longer see the active private room or spectate it
    let carol_playing: Value = carol
        .get(server.url("/api/rooms"))
        .send()
        .await
        .expect("carol rooms playing")
        .json()
        .await
        .expect("rooms json");
    assert!(!carol_playing["rooms"]
        .as_array()
        .expect("arr")
        .iter()
        .any(|r| r["id"].as_str() == Some(room_id.as_str())));

    let spec_resp = carol
        .post(server.url(&format!("/api/rooms/{room_id}/spectate")))
        .send()
        .await
        .expect("carol spectate");
    assert_eq!(spec_resp.status(), StatusCode::CONFLICT);

    // Finish match cleanly via resign so replay is persisted
    send_json(&mut ws_a, json!({ "type": "action", "payload": { "action": "resign" } })).await;
    let finished = wait_for_snapshot(&mut ws_a, |s| s["status"] == "finished").await;
    let match_id = finished["last_match_id"]
        .as_str()
        .expect("match id")
        .to_string();

    // Non-participant Carol cannot list or open replay; participants Alice & Bob can
    let carol_matches: Value = carol
        .get(server.url("/api/matches"))
        .send()
        .await
        .expect("carol matches")
        .json()
        .await
        .expect("matches json");
    assert!(!carol_matches["matches"]
        .as_array()
        .expect("arr")
        .iter()
        .any(|m| m["id"].as_str() == Some(match_id.as_str())));

    let carol_replay = carol
        .get(server.url(&format!("/api/matches/{match_id}")))
        .send()
        .await
        .expect("carol replay");
    assert_eq!(carol_replay.status(), StatusCode::FORBIDDEN);

    let bob_replay = bob
        .get(server.url(&format!("/api/matches/{match_id}")))
        .send()
        .await
        .expect("bob replay");
    assert_eq!(bob_replay.status(), StatusCode::OK);
}

#[tokio::test]
async fn logout_revokes_cookie_and_disconnects_active_websocket() {
    let server = TestServer::spawn().await;
    let (alice, cookie) = register_user(&server, "logout_alice").await;

    let created: Value = alice
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku", "name": "Revoke Test" }))
        .send()
        .await
        .expect("create")
        .json()
        .await
        .expect("json");
    let room_id = created["room"]["id"].as_str().expect("id").to_string();

    let mut ws = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &cookie).await;
    let _ = wait_for_snapshot(&mut ws, |s| s["id"] == room_id).await;

    let logout_resp = alice
        .post(server.url("/api/auth/logout"))
        .send()
        .await
        .expect("logout");
    assert_eq!(logout_resp.status(), StatusCode::OK);

    // Pre-logout cookie cannot be replayed against /api/auth/me, protected APIs, or new WS
    let raw_client = Client::new();
    let replay_me: Value = raw_client
        .get(server.url("/api/auth/me"))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await
        .expect("replay me")
        .json()
        .await
        .expect("me json");
    assert!(replay_me["user"].is_null());

    let replay_rooms = raw_client
        .get(server.url("/api/rooms"))
        .header(reqwest::header::COOKIE, &cookie)
        .send()
        .await
        .expect("replay rooms");
    assert_eq!(replay_rooms.status(), StatusCode::UNAUTHORIZED);

    let mut bad_ws_req = server
        .ws_url(&format!("/ws/rooms/{room_id}"))
        .into_client_request()
        .expect("req");
    bad_ws_req
        .headers_mut()
        .insert("Cookie", HeaderValue::from_str(&cookie).expect("hdr"));
    assert!(tokio_tungstenite::connect_async(bad_ws_req).await.is_err());

    // Already-open WebSocket is closed promptly after logout
    let closed = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(msg) = ws.next().await {
            if matches!(msg, Ok(Message::Close(_)) | Err(_)) {
                return true;
            }
        }
        true
    })
    .await
    .expect("ws close wait");
    assert!(closed);
}

#[tokio::test]
async fn ws_origin_validation_blocks_cross_origin_requests() {
    let server = TestServer::spawn().await;
    let (alice, cookie) = register_user(&server, "origin_alice").await;
    let created: Value = alice
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku", "name": "Origin Guard" }))
        .send()
        .await
        .expect("create")
        .json()
        .await
        .expect("json");
    let room_id = created["room"]["id"].as_str().expect("id").to_string();

    let mut cross_req = server
        .ws_url(&format!("/ws/rooms/{room_id}"))
        .into_client_request()
        .expect("req");
    cross_req
        .headers_mut()
        .insert("Cookie", HeaderValue::from_str(&cookie).expect("cookie"));
    cross_req.headers_mut().insert(
        "Origin",
        HeaderValue::from_static("http://evil.attacker.example"),
    );
    let err = tokio_tungstenite::connect_async(cross_req)
        .await
        .expect_err("cross origin must fail");
    let err_str = err.to_string();
    assert!(err_str.contains("403"), "expected 403 rejection, got {err_str}");

    let mut same_req = server
        .ws_url(&format!("/ws/rooms/{room_id}"))
        .into_client_request()
        .expect("req");
    same_req
        .headers_mut()
        .insert("Cookie", HeaderValue::from_str(&cookie).expect("cookie"));
    same_req.headers_mut().insert(
        "Origin",
        HeaderValue::from_str(&format!("http://{}", server.addr)).expect("origin"),
    );
    assert!(tokio_tungstenite::connect_async(same_req).await.is_ok());
}

#[tokio::test]
async fn host_kick_forfeit_cleanup_and_room_cap() {
    let server =
        TestServer::spawn_with_timeouts(Duration::from_millis(80), Duration::from_secs(120)).await;
    let (alice, alice_cookie) = register_user(&server, "host_alice").await;
    let (bob, bob_cookie) = register_user(&server, "guest_bob").await;

    let created: Value = alice
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku", "name": "Kick And Forfeit" }))
        .send()
        .await
        .expect("create")
        .json()
        .await
        .expect("json");
    let room_id = created["room"]["id"].as_str().expect("id").to_string();

    let bob_join = bob
        .post(server.url(&format!("/api/rooms/{room_id}/join")))
        .send()
        .await
        .expect("bob join");
    assert_eq!(bob_join.status(), StatusCode::OK);

    let mut ws_a = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &alice_cookie).await;
    let mut ws_b = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &bob_cookie).await;
    let both_connected = |s: &Value| {
        s["seats"][0]["connected"] == true && s["seats"][1]["connected"] == true
    };
    let _ = wait_for_snapshot(&mut ws_a, both_connected).await;
    let _ = wait_for_snapshot(&mut ws_b, both_connected).await;

    // Non-host Bob cannot kick host Alice
    send_json(&mut ws_b, json!({ "type": "kick", "payload": { "seat": 0 } })).await;
    let err_msg = loop {
        let msg = recv_json(&mut ws_b).await;
        if msg["type"] == "error" {
            break msg;
        }
    };
    assert_eq!(err_msg["payload"]["code"], "not_host");

    // Host Alice kicks Bob from seat 1
    send_json(&mut ws_a, json!({ "type": "kick", "payload": { "seat": 1 } })).await;
    let kicked_snap = wait_for_snapshot(&mut ws_a, |s| s["seats"][1]["user_id"].is_null()).await;
    assert!(kicked_snap["seats"][1]["user_id"].is_null());

    // Bob rejoins, game starts, Bob disconnects and forfeits after grace period, Alice rematches
    assert_eq!(
        bob.post(server.url(&format!("/api/rooms/{room_id}/join")))
            .send()
            .await
            .expect("rejoin")
            .status(),
        StatusCode::OK
    );
    let mut ws_b2 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &bob_cookie).await;
    let _ = wait_for_snapshot(&mut ws_a, both_connected).await;
    let _ = wait_for_snapshot(&mut ws_b2, both_connected).await;

    send_json(&mut ws_b2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    let _ = wait_for_snapshot(&mut ws_a, |s| s["seats"][1]["ready"] == true).await;
    send_json(&mut ws_a, json!({ "type": "start" })).await;
    let _ = wait_for_snapshot(&mut ws_a, |s| s["status"] == "playing").await;

    // Drop Bob's WebSocket and wait for pause_grace (80ms) + ticker (500ms) forfeit
    drop(ws_b2);
    let finished_snap = wait_for_snapshot(&mut ws_a, |s| s["status"] == "finished").await;
    assert_eq!(finished_snap["outcome"]["winners"], json!([0]));

    // Rematch must vacate Bob's forfeited seat rather than ghost-squatting it
    send_json(&mut ws_a, json!({ "type": "rematch" })).await;
    let rematch_snap = wait_for_snapshot(&mut ws_a, |s| s["status"] == "waiting").await;
    assert!(rematch_snap["seats"][0]["user_id"].is_string());
    assert!(rematch_snap["seats"][1]["user_id"].is_null());

    // Per-host active room cap (MAX_ROOMS_PER_HOST)
    for idx in 1..MAX_ROOMS_PER_HOST {
        let resp = alice
            .post(server.url("/api/rooms"))
            .json(&json!({ "game_type": "gomoku", "name": format!("Extra {idx}") }))
            .send()
            .await
            .expect("create extra room");
        assert_eq!(resp.status(), StatusCode::OK);
    }
    let capped = alice
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku", "name": "Over Cap" }))
        .send()
        .await
        .expect("create over cap");
    assert_eq!(capped.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn rate_limits_prevent_lockout_dos_spoofed_xff_and_register_spam() {
    // 1. Cross-IP isolation prevents locking out another IP's victim account
    let limiter = LoginRateLimiter::new(12, Duration::from_secs(60));
    for _ in 0..12 {
        assert!(limiter.check_and_record("10.0.0.1", "victim"));
    }
    assert!(!limiter.is_allowed("10.0.0.1", "victim"));
    assert!(limiter.is_allowed("10.0.0.2", "victim"));

    // 2. Spoofing X-Forwarded-For without TRUST_PROXY does not bypass login rate limit
    let server = TestServer::spawn().await;
    let (_, _) = register_user(&server, "target_user").await;
    let attacker = http_client();
    for i in 0..12 {
        let resp = attacker
            .post(server.url("/api/auth/login"))
            .header("X-Forwarded-For", format!("203.0.113.{}", i + 1))
            .json(&json!({ "username": "target_user", "password": "wrong-password" }))
            .send()
            .await
            .expect("bad login");
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let blocked = attacker
        .post(server.url("/api/auth/login"))
        .header("X-Forwarded-For", "203.0.113.99")
        .json(&json!({ "username": "target_user", "password": "wrong-password" }))
        .send()
        .await
        .expect("rate limited login");
    assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);

    // 3. Register endpoint also enforces IP sliding-window cap
    let mut reg_server_client = http_client();
    let reg_server = TestServer::spawn().await;
    for i in 0..20 {
        let resp = reg_server_client
            .post(reg_server.url("/api/auth/register"))
            .json(&json!({ "username": format!("spam_{i}"), "password": "pass1234" }))
            .send()
            .await
            .expect("reg");
        assert_eq!(resp.status(), StatusCode::OK);
    }
    reg_server_client = http_client();
    let reg_limited = reg_server_client
        .post(reg_server.url("/api/auth/register"))
        .json(&json!({ "username": "spam_21", "password": "pass1234" }))
        .send()
        .await
        .expect("reg limited");
    assert_eq!(reg_limited.status(), StatusCode::TOO_MANY_REQUESTS);
}

#[test]
fn draw_offer_spam_is_bounded_per_seat() {
    let mut game = GomokuGame::new();
    for _ in 0..10 {
        game.apply(0, GomokuAction::OfferDraw)
            .expect("offer draw within cap");
        game.apply(1, GomokuAction::RespondDraw { accept: false })
            .expect("decline draw");
    }
    assert!(game.apply(0, GomokuAction::OfferDraw).is_err());
}

#[tokio::test]
async fn non_host_rematch_denied_and_user_secrets_redacted() {
    // 1. Database rejects unknown URL schemes and User Debug/Serialize redact password_hash
    let bad_db = Database::connect("mysql://user:pass@localhost/game").await;
    assert!(matches!(bad_db, Err(DbError::InvalidData(_))));

    let u = User {
        id: "u1".to_string(),
        username: "secret_tester".to_string(),
        password_hash: "super_secret_hash_value".to_string(),
        created_at: chrono::Utc::now(),
    };
    let dbg = format!("{u:?}");
    assert!(!dbg.contains("super_secret_hash_value"));
    assert!(dbg.contains("[REDACTED]"));
    let json_val = serde_json::to_value(&u).expect("serialize user");
    assert!(json_val.get("password_hash").is_none());

    // 2. Non-host cannot trigger rematch on finished room
    let server = TestServer::spawn().await;
    let (host, host_cookie) = register_user(&server, "rm_host").await;
    let (guest, guest_cookie) = register_user(&server, "rm_guest").await;

    let created: Value = host
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku", "name": "Rematch Host Gate" }))
        .send()
        .await
        .expect("create")
        .json()
        .await
        .expect("json");
    let room_id = created["room"]["id"].as_str().expect("id").to_string();
    assert_eq!(
        guest
            .post(server.url(&format!("/api/rooms/{room_id}/join")))
            .send()
            .await
            .expect("join")
            .status(),
        StatusCode::OK
    );

    let mut ws_h = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &host_cookie).await;
    let mut ws_g = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &guest_cookie).await;
    let _ = wait_for_snapshot(&mut ws_h, |s| s["seats"][1]["connected"] == true).await;
    let _ = wait_for_snapshot(&mut ws_g, |s| s["seats"][1]["connected"] == true).await;

    send_json(&mut ws_g, json!({ "type": "ready", "payload": { "ready": true } })).await;
    let _ = wait_for_snapshot(&mut ws_h, |s| s["seats"][1]["ready"] == true).await;
    send_json(&mut ws_h, json!({ "type": "start" })).await;
    let _ = wait_for_snapshot(&mut ws_h, |s| s["status"] == "playing").await;
    let _ = wait_for_snapshot(&mut ws_g, |s| s["status"] == "playing").await;

    send_json(&mut ws_g, json!({ "type": "action", "payload": { "action": "resign" } })).await;
    let _ = wait_for_snapshot(&mut ws_h, |s| s["status"] == "finished").await;
    let _ = wait_for_snapshot(&mut ws_g, |s| s["status"] == "finished").await;

    // Guest tries rematch -> rejected with not_host
    send_json(&mut ws_g, json!({ "type": "rematch" })).await;
    let err_msg = loop {
        let m = recv_json(&mut ws_g).await;
        if m["type"] == "error" {
            break m;
        }
    };
    assert_eq!(err_msg["payload"]["code"], "not_host");

    // Host triggers rematch -> resets to waiting cleanly
    send_json(&mut ws_h, json!({ "type": "rematch" })).await;
    let reset_snap = wait_for_snapshot(&mut ws_h, |s| s["status"] == "waiting").await;
    assert_eq!(reset_snap["status"], "waiting");
}
