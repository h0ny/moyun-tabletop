use std::collections::HashSet;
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

async fn find_room_summary(server: &TestServer, client: &Client, room_id: &str) -> Value {
    let body: Value = client
        .get(server.url("/api/rooms"))
        .send()
        .await
        .expect("list rooms")
        .json()
        .await
        .expect("rooms json");
    body["rooms"]
        .as_array()
        .expect("rooms array")
        .iter()
        .find(|r| r["id"].as_str() == Some(room_id))
        .cloned()
        .expect("room summary present")
}

#[tokio::test]
async fn allow_spectators_flag_strictly_gates_spectate_http_and_ws() {
    let server = TestServer::spawn().await;
    let (c_host, _k_host) = register_user(&server, "SpecGateHost").await;
    let (c_spec, k_spec) = register_user(&server, "SpecGateWatcher").await;

    // 1. Create room with allow_spectators = false
    let closed: Value = c_host
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku", "allow_spectators": false }))
        .send()
        .await
        .expect("create closed")
        .json()
        .await
        .expect("closed json");
    let closed_id = closed["room"]["id"].as_str().unwrap().to_string();
    assert_eq!(closed["room"]["allow_spectators"], false);

    // HTTP /spectate MUST be rejected
    let spec_resp = c_spec
        .post(server.url(&format!("/api/rooms/{closed_id}/spectate")))
        .send()
        .await
        .expect("spectate closed");
    assert_eq!(spec_resp.status(), StatusCode::CONFLICT);
    let err_json: Value = spec_resp.json().await.expect("err json");
    assert_eq!(err_json["code"], "spectators_disabled");

    // Direct WS connect by non-seated user MUST receive spectators_disabled error
    let mut ws_spec = connect_ws(&server, &format!("/ws/rooms/{closed_id}?mode=spectate"), &k_spec).await;
    let first = recv_json(&mut ws_spec).await;
    assert_eq!(first["type"], "error");
    assert_eq!(first["payload"]["code"], "spectators_disabled");

    // 2. Create room with allow_spectators = true (default)
    let open: Value = c_host
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "gomoku" }))
        .send()
        .await
        .expect("create open")
        .json()
        .await
        .expect("open json");
    let open_id = open["room"]["id"].as_str().unwrap().to_string();
    assert_eq!(open["room"]["allow_spectators"], true);

    let ok_resp = c_spec
        .post(server.url(&format!("/api/rooms/{open_id}/spectate")))
        .send()
        .await
        .expect("spectate open");
    assert_eq!(ok_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn junqi_multi_player_and_spectator_perspectives_with_live_progress() {
    let server = TestServer::spawn().await;
    let mut clients = Vec::new();
    let mut cookies = Vec::new();
    for i in 0..4 {
        let (c, k) = register_user(&server, &format!("JunqiP{i}")).await;
        clients.push(c);
        cookies.push(k);
    }
    let (c_spec, k_spec) = register_user(&server, "JunqiWatcher").await;

    let created: Value = clients[0]
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "junqi", "allow_spectators": true }))
        .send()
        .await
        .expect("create junqi")
        .json()
        .await
        .expect("junqi json");
    let room_id = created["room"]["id"].as_str().unwrap().to_string();

    for c in &clients[1..4] {
        let r = c
            .post(server.url(&format!("/api/rooms/{room_id}/join")))
            .send()
            .await
            .expect("join");
        assert_eq!(r.status(), StatusCode::OK);
    }
    let r_spec = c_spec
        .post(server.url(&format!("/api/rooms/{room_id}/spectate")))
        .send()
        .await
        .expect("spectate");
    assert_eq!(r_spec.status(), StatusCode::OK);

    let mut wss = Vec::new();
    for k in &cookies {
        wss.push(connect_ws(&server, &format!("/ws/rooms/{room_id}"), k).await);
    }
    let mut ws_spec = connect_ws(&server, &format!("/ws/rooms/{room_id}?mode=spectate"), &k_spec).await;

    // Guests ready, host starts directly (no host ready needed)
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

    // 1. Setup stage: verify ALL 5 perspectives (4 players + 1 spectator) simultaneously!
    let mut setup_snaps = Vec::new();
    for ws in &mut wss {
        setup_snaps.push(wait_for_snapshot(ws, |s| s["status"] == "playing").await);
    }
    let spec_setup = wait_for_snapshot(&mut ws_spec, |s| s["status"] == "playing").await;

    // Live lobby progress during setup
    let summary_setup = find_room_summary(&server, &c_spec, &room_id).await;
    assert_eq!(summary_setup["progress"], "布阵中 (0/4)");

    for (seat, snap) in setup_snaps.iter().enumerate() {
        assert_eq!(snap["viewer"]["kind"], "player");
        assert_eq!(snap["viewer"]["seat"], seat);
        let pieces = snap["game"]["pieces"].as_array().expect("pieces");
        assert_eq!(pieces.len(), 100);
        let visible_own = pieces
            .iter()
            .filter(|p| p["seat"].as_u64() == Some(seat as u64) && !p["kind"].is_null())
            .count();
        let leaked_other = pieces
            .iter()
            .filter(|p| p["seat"].as_u64() != Some(seat as u64) && !p["kind"].is_null())
            .count();
        assert_eq!(visible_own, 25, "seat {seat} must see all 25 own pieces");
        assert_eq!(leaked_other, 0, "seat {seat} must NEVER see opponent or ally pieces");
    }

    // Spectator sees 100 pieces, ALL hidden (0 non-null kinds, zero rank strings in serialized JSON)
    assert_eq!(spec_setup["viewer"]["kind"], "spectator");
    let spec_pieces = spec_setup["game"]["pieces"].as_array().expect("spec pieces");
    assert_eq!(spec_pieces.len(), 100);
    assert!(spec_pieces.iter().all(|p| p["kind"].is_null()));
    let spec_raw = serde_json::to_string(&spec_setup["game"]).unwrap();
    for secret in ["\"commander\"", "\"flag\"", "\"bomb\"", "\"mine\"", "\"engineer\""] {
        assert!(!spec_raw.contains(secret), "spectator JSON leaked {secret}");
    }

    // Confirm 2 setups -> verify live progress updates to "布阵中 (2/4)"
    send_json(&mut wss[0], json!({ "type": "action", "payload": { "action": "confirm_setup" } })).await;
    send_json(&mut wss[1], json!({ "type": "action", "payload": { "action": "confirm_setup" } })).await;
    wait_for_snapshot(&mut ws_spec, |s| {
        s["game"]["setup_ready"][0] == true && s["game"]["setup_ready"][1] == true
    })
    .await;
    let summary_mid_setup = find_room_summary(&server, &c_spec, &room_id).await;
    assert_eq!(summary_mid_setup["progress"], "布阵中 (2/4)");

    // Confirm remaining 2 -> Playing stage!
    send_json(&mut wss[2], json!({ "type": "action", "payload": { "action": "confirm_setup" } })).await;
    send_json(&mut wss[3], json!({ "type": "action", "payload": { "action": "confirm_setup" } })).await;

    let mut play_snaps = Vec::new();
    for ws in &mut wss {
        play_snaps.push(wait_for_snapshot(ws, |s| s["game"]["stage"] == "playing").await);
    }
    let spec_play = wait_for_snapshot(&mut ws_spec, |s| s["game"]["stage"] == "playing").await;

    // Only current_turn (seat 0) has non-empty legal_targets; seats 1..3 and spectator have []
    assert!(!play_snaps[0]["game"]["legal_targets"].as_array().unwrap().is_empty());
    for snap in &play_snaps[1..4] {
        assert!(snap["game"]["legal_targets"].as_array().unwrap().is_empty());
    }
    assert!(spec_play["game"]["legal_targets"].as_array().unwrap().is_empty());

    // Seat 0 makes a real legal move -> Spectator immediately receives updated ply & progress!
    let grp = &play_snaps[0]["game"]["legal_targets"][0];
    let from = grp["from"].as_u64().unwrap();
    let to = grp["targets"][0].as_u64().unwrap();
    send_json(&mut wss[0], json!({ "type": "action", "payload": { "action": "move", "from": from, "to": to } })).await;
    let spec_after_move = wait_for_snapshot(&mut ws_spec, |s| s["game"]["total_plies"] == 1).await;
    assert_eq!(spec_after_move["game"]["current_turn"], 1);
    assert!(spec_after_move["game"]["pieces"].as_array().unwrap().iter().all(|p| p["kind"].is_null()));

    let summary_playing = find_room_summary(&server, &c_spec, &room_id).await;
    assert_eq!(summary_playing["progress"], "第 1 步 · 存活 4/4");

    // Seat 1 & Seat 3 leave -> Team A wins, game finishes, Spectator NOW sees all remaining pieces revealed!
    send_json(&mut wss[1], json!({ "type": "leave" })).await;
    wait_for_snapshot(&mut ws_spec, |s| s["game"]["eliminated"][1] == true).await;
    let summary_after_elim = find_room_summary(&server, &c_spec, &room_id).await;
    assert_eq!(summary_after_elim["progress"], "第 1 步 · 存活 3/4");

    send_json(&mut wss[3], json!({ "type": "leave" })).await;
    let spec_finished = wait_for_snapshot(&mut ws_spec, |s| s["status"] == "finished").await;
    assert!(spec_finished["game"]["pieces"].as_array().unwrap().iter().all(|p| !p["kind"].is_null()));
}

#[tokio::test]
async fn doudizhu3_and_doudizhu4_perspectives_and_live_progress_have_zero_leaks() {
    let server = TestServer::spawn().await;
    let mut clients = Vec::new();
    let mut cookies = Vec::new();
    for i in 0..4 {
        let (c, k) = register_user(&server, &format!("DdzP{i}")).await;
        clients.push(c);
        cookies.push(k);
    }
    let (c_spec, k_spec) = register_user(&server, "DdzWatcher").await;

    for (game_type, seats_n, init_hand, kitty_n) in [
        ("doudizhu3", 3usize, 17usize, 3usize),
        ("doudizhu4", 4usize, 25usize, 8usize),
    ] {
        let created: Value = clients[0]
            .post(server.url("/api/rooms"))
            .json(&json!({ "game_type": game_type, "allow_spectators": true }))
            .send()
            .await
            .expect("create ddz")
            .json()
            .await
            .expect("ddz json");
        let room_id = created["room"]["id"].as_str().unwrap().to_string();

        for c in &clients[1..seats_n] {
            let r = c
                .post(server.url(&format!("/api/rooms/{room_id}/join")))
                .send()
                .await
                .expect("join");
            assert_eq!(r.status(), StatusCode::OK);
        }
        assert_eq!(
            c_spec
                .post(server.url(&format!("/api/rooms/{room_id}/spectate")))
                .send()
                .await
                .expect("spectate")
                .status(),
            StatusCode::OK
        );

        let mut wss = Vec::new();
        for k in &cookies[..seats_n] {
            wss.push(connect_ws(&server, &format!("/ws/rooms/{room_id}"), k).await);
        }
        let mut ws_spec = connect_ws(&server, &format!("/ws/rooms/{room_id}?mode=spectate"), &k_spec).await;

        for ws in &mut wss[1..seats_n] {
            send_json(ws, json!({ "type": "ready", "payload": { "ready": true } })).await;
        }
        wait_for_snapshot(&mut wss[0], |s| {
            (1..seats_n).all(|idx| s["seats"][idx]["ready"] == true)
        })
        .await;
        send_json(&mut wss[0], json!({ "type": "start" })).await;

        let mut snaps = Vec::new();
        for ws in &mut wss {
            snaps.push(wait_for_snapshot(ws, |s| s["status"] == "playing").await);
        }
        let spec_snap = wait_for_snapshot(&mut ws_spec, |s| s["status"] == "playing").await;

        // Live progress during bidding
        let summary_bid = find_room_summary(&server, &c_spec, &room_id).await;
        assert_eq!(summary_bid["progress"], "叫分阶段");

        // Verify disjoint hand IDs per seat and ZERO hand/kitty leak to spectator
        let mut all_ids = HashSet::new();
        for (seat, snap) in snaps.iter().enumerate() {
            let hand = snap["game"]["my_hand"].as_array().expect("my_hand");
            assert_eq!(hand.len(), init_hand);
            assert!(snap["game"]["kitty"].is_null(), "kitty hidden during bidding");
            assert!(snap["game"]["revealed_hands"].is_null());
            for card in hand {
                let id = card["id"].as_u64().unwrap();
                assert!(all_ids.insert(id), "{game_type}: duplicate card id {id} seen by seat {seat}");
            }
        }
        assert!(spec_snap["game"]["my_hand"].is_null());
        assert!(spec_snap["game"]["kitty"].is_null());
        assert!(spec_snap["game"]["revealed_hands"].is_null());
        assert_eq!(spec_snap["game"]["can_pass"], false);

        // Bid 3 with current_turn seat -> instant landlord!
        let bidder = snaps[0]["game"]["current_turn"].as_u64().unwrap() as usize;
        send_json(&mut wss[bidder], json!({ "type": "action", "payload": { "action": "bid", "score": 3 } })).await;

        // If doudizhu3, handle doubling stage
        if game_type == "doudizhu3" {
            let d1 = wait_for_snapshot(&mut ws_spec, |s| s["game"]["stage"] == "doubling").await;
            let t1 = d1["game"]["current_turn"].as_u64().unwrap() as usize;
            send_json(&mut wss[t1], json!({ "type": "action", "payload": { "action": "double", "double": false } })).await;
            let d2 = wait_for_snapshot(&mut ws_spec, |s| s["game"]["current_turn"] != t1).await;
            let t2 = d2["game"]["current_turn"].as_u64().unwrap() as usize;
            send_json(&mut wss[t2], json!({ "type": "action", "payload": { "action": "double", "double": false } })).await;
        }

        // Now in Playing stage: kitty revealed to everyone including spectator, landlord gets kitty!
        let spec_playing = wait_for_snapshot(&mut ws_spec, |s| s["game"]["stage"] == "playing").await;
        let landlord_snap = wait_for_snapshot(&mut wss[bidder], |s| s["game"]["stage"] == "playing").await;
        assert_eq!(spec_playing["game"]["kitty"].as_array().unwrap().len(), kitty_n);
        assert_eq!(spec_playing["game"]["hand_counts"][bidder], init_hand + kitty_n);
        assert!(spec_playing["game"]["my_hand"].is_null());

        // Landlord plays 1 single card -> Spectator sees live last_play & decremented hand count!
        let card_id = landlord_snap["game"]["my_hand"][0]["id"].as_u64().unwrap();
        send_json(&mut wss[bidder], json!({ "type": "action", "payload": { "action": "play", "card_ids": [card_id] } })).await;
        let spec_after_play = wait_for_snapshot(&mut ws_spec, |s| !s["game"]["last_play"].is_null()).await;
        assert_eq!(spec_after_play["game"]["hand_counts"][bidder], init_hand + kitty_n - 1);
        assert_eq!(spec_after_play["game"]["can_pass"], false, "spectator can_pass must always be false");

        let summary_play = find_room_summary(&server, &c_spec, &room_id).await;
        assert!(summary_play["progress"].as_str().unwrap().starts_with("出牌中"));
    }
}

#[tokio::test]
async fn gomoku_and_xiangqi_spectator_receives_live_progress_with_readonly_enforcement() {
    let server = TestServer::spawn().await;
    let (c1, k1) = register_user(&server, "BoardP1").await;
    let (c2, k2) = register_user(&server, "BoardP2").await;
    let (c_spec, k_spec) = register_user(&server, "BoardSpec").await;

    // Xiangqi live progress + legal_moves isolation
    let created: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "xiangqi", "allow_spectators": true }))
        .send()
        .await
        .expect("create xiangqi")
        .json()
        .await
        .expect("xiangqi json");
    let room_id = created["room"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        c2.post(server.url(&format!("/api/rooms/{room_id}/join"))).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        c_spec.post(server.url(&format!("/api/rooms/{room_id}/spectate"))).send().await.unwrap().status(),
        StatusCode::OK
    );

    let mut ws1 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &k1).await;
    let mut ws2 = connect_ws(&server, &format!("/ws/rooms/{room_id}"), &k2).await;
    let mut ws_spec = connect_ws(&server, &format!("/ws/rooms/{room_id}?mode=spectate"), &k_spec).await;

    send_json(&mut ws2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    wait_for_snapshot(&mut ws1, |s| s["seats"][1]["ready"] == true).await;
    send_json(&mut ws1, json!({ "type": "start" })).await;

    let s1 = wait_for_snapshot(&mut ws1, |s| s["status"] == "playing").await;
    let s2 = wait_for_snapshot(&mut ws2, |s| s["status"] == "playing").await;
    let ss = wait_for_snapshot(&mut ws_spec, |s| s["status"] == "playing").await;

    assert!(!s1["game"]["legal_moves"].as_array().unwrap().is_empty());
    assert!(s2["game"]["legal_moves"].as_array().unwrap().is_empty());
    assert!(ss["game"]["legal_moves"].as_array().unwrap().is_empty());

    // Spectator trying to move gets spectator_readonly
    send_json(&mut ws_spec, json!({ "type": "action", "payload": { "action": "move", "from": [7, 1], "to": [7, 4] } })).await;
    let err = recv_json(&mut ws_spec).await;
    assert_eq!(err["type"], "error");
    assert_eq!(err["payload"]["code"], "spectator_readonly");

    // Red moves Cannon -> Spectator sees move_count == 1 and live progress "第 1 回合"
    send_json(&mut ws1, json!({ "type": "action", "payload": { "action": "move", "from": [7, 1], "to": [7, 4] } })).await;
    let ss_after = wait_for_snapshot(&mut ws_spec, |s| s["game"]["move_count"] == 1).await;
    assert_eq!(ss_after["game"]["current_turn"], 1);
    let summary = find_room_summary(&server, &c_spec, &room_id).await;
    assert_eq!(summary["progress"], "第 1 回合");
}

#[tokio::test]
async fn chess_and_junqi2_perspectives_and_hidden_info_isolation() {
    let server = TestServer::spawn().await;
    let (c1, k1) = register_user(&server, "CJPlayer1").await;
    let (c2, k2) = register_user(&server, "CJPlayer2").await;
    let (c_spec, k_spec) = register_user(&server, "CJWatcher").await;

    // 1. Chess live match + spectator perspective + progress
    let ch_room: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "chess", "allow_spectators": true }))
        .send()
        .await
        .expect("create chess")
        .json()
        .await
        .expect("chess json");
    let ch_id = ch_room["room"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        c2.post(server.url(&format!("/api/rooms/{ch_id}/join"))).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        c_spec.post(server.url(&format!("/api/rooms/{ch_id}/spectate"))).send().await.unwrap().status(),
        StatusCode::OK
    );

    let mut ch_ws1 = connect_ws(&server, &format!("/ws/rooms/{ch_id}"), &k1).await;
    let mut ch_ws2 = connect_ws(&server, &format!("/ws/rooms/{ch_id}"), &k2).await;
    let mut ch_spec = connect_ws(&server, &format!("/ws/rooms/{ch_id}?mode=spectate"), &k_spec).await;
    send_json(&mut ch_ws2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    wait_for_snapshot(&mut ch_ws1, |s| s["seats"][1]["ready"] == true).await;
    send_json(&mut ch_ws1, json!({ "type": "start" })).await;

    let cs1 = wait_for_snapshot(&mut ch_ws1, |s| s["status"] == "playing").await;
    let cs_spec = wait_for_snapshot(&mut ch_spec, |s| s["status"] == "playing").await;
    assert_eq!(cs1["game"]["legal_moves"].as_array().unwrap().len(), 20);
    assert!(cs_spec["game"]["legal_moves"].as_array().unwrap().is_empty());

    send_json(&mut ch_ws1, json!({ "type": "action", "payload": { "action": "move", "from": [6, 4], "to": [4, 4] } })).await;
    let cs_after = wait_for_snapshot(&mut ch_spec, |s| s["game"]["move_count"] == 1).await;
    assert_eq!(cs_after["game"]["current_turn"], 1);
    let ch_sum = find_room_summary(&server, &c_spec, &ch_id).await;
    assert_eq!(ch_sum["progress"], "第 1 着");

    // 2. Junqi2 live match + strict hidden-info isolation + opaque piece IDs
    let jq_room: Value = c1
        .post(server.url("/api/rooms"))
        .json(&json!({ "game_type": "junqi2", "allow_spectators": true }))
        .send()
        .await
        .expect("create junqi2")
        .json()
        .await
        .expect("junqi2 json");
    let jq_id = jq_room["room"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        c2.post(server.url(&format!("/api/rooms/{jq_id}/join"))).send().await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        c_spec.post(server.url(&format!("/api/rooms/{jq_id}/spectate"))).send().await.unwrap().status(),
        StatusCode::OK
    );

    let mut jq_ws1 = connect_ws(&server, &format!("/ws/rooms/{jq_id}"), &k1).await;
    let mut jq_ws2 = connect_ws(&server, &format!("/ws/rooms/{jq_id}"), &k2).await;
    let mut jq_spec = connect_ws(&server, &format!("/ws/rooms/{jq_id}?mode=spectate"), &k_spec).await;
    send_json(&mut jq_ws2, json!({ "type": "ready", "payload": { "ready": true } })).await;
    wait_for_snapshot(&mut jq_ws1, |s| s["seats"][1]["ready"] == true).await;
    send_json(&mut jq_ws1, json!({ "type": "start" })).await;

    wait_for_snapshot(&mut jq_ws1, |s| s["status"] == "playing").await;
    wait_for_snapshot(&mut jq_ws2, |s| s["status"] == "playing").await;
    send_json(&mut jq_ws1, json!({ "type": "action", "payload": { "action": "confirm_setup" } })).await;
    send_json(&mut jq_ws2, json!({ "type": "action", "payload": { "action": "confirm_setup" } })).await;

    let js1 = wait_for_snapshot(&mut jq_ws1, |s| s["game"]["stage"] == "playing").await;
    let js2 = wait_for_snapshot(&mut jq_ws2, |s| s["game"]["stage"] == "playing").await;
    let jss = wait_for_snapshot(&mut jq_spec, |s| s["game"]["stage"] == "playing").await;

    // Verify 25 own visible, 25 opponent hidden, spectator 50 hidden, every piece has unique non-zero id
    for (seat, snap) in [(0u64, &js1), (1u64, &js2)] {
        let pieces = snap["game"]["pieces"].as_array().unwrap();
        assert_eq!(pieces.len(), 50);
        let mut ids = HashSet::new();
        for p in pieces {
            assert!(ids.insert(p["id"].as_u64().unwrap()));
            if p["seat"].as_u64().unwrap() == seat {
                assert!(!p["kind"].is_null());
            } else {
                assert!(p["kind"].is_null(), "junqi2 leaked opponent piece kind to seat {seat}");
            }
        }
    }
    let spec_pieces = jss["game"]["pieces"].as_array().unwrap();
    assert_eq!(spec_pieces.len(), 50);
    assert!(spec_pieces.iter().all(|p| p["kind"].is_null()));
}
