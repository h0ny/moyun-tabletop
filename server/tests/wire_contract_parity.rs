//! Executable Rust <-> TypeScript wire contract parity check.
//! Replaces manual markdown protocol tables by verifying that every serialized Rust DTO key
//! exists on the corresponding TypeScript interface in `web/src/core/types.ts`, and that
//! every documented frontend action JSON payload deserializes cleanly into Rust.

use std::collections::HashSet;
use std::path::Path;

use game_server::games::{GameEngine, GameType, TimerConfig, Viewer};
use game_server::protocol::{
    ClockSnapshot, MatchPlayerEntry, MatchReplayDetail, MatchSummaryItem, ReplayStep, RoomSnapshot,
    RoomStatus, RoomSummary, SeatInfo,
};
use serde_json::{json, Value};

fn extract_ts_interface_fields(ts_source: &str, interface_name: &str) -> HashSet<String> {
    let header = format!("export interface {interface_name} {{");
    let start = ts_source
        .find(&header)
        .unwrap_or_else(|| panic!("missing TS interface `{interface_name}` in web/src/core/types.ts"));
    let body = &ts_source[start + header.len()..];
    let end = body
        .find("\n}")
        .unwrap_or_else(|| panic!("unterminated TS interface `{interface_name}`"));
    let block = &body[..end];

    block
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with("/*") {
                return None;
            }
            let name = trimmed.split(':').next()?.trim().trim_end_matches('?');
            if name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !name.is_empty() {
                Some(name.to_string())
            } else {
                None
            }
        })
        .collect()
}

fn assert_rust_json_matches_ts_interface(ts_source: &str, interface_name: &str, value: &Value) {
    let ts_fields = extract_ts_interface_fields(ts_source, interface_name);
    let obj = value
        .as_object()
        .unwrap_or_else(|| panic!("{interface_name}: serialized value is not a JSON object"));
    for key in obj.keys() {
        assert!(
            ts_fields.contains(key),
            "Rust DTO key `{key}` is missing from TypeScript interface `{interface_name}` (keys in TS: {ts_fields:?})"
        );
    }
}

#[test]
fn rust_dtos_and_game_views_match_typescript_interfaces() {
    let ts_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/src/core/types.ts");
    let ts_source = std::fs::read_to_string(&ts_path).expect("read web/src/core/types.ts");

    // 1. RoomSummary
    let summary = RoomSummary {
        id: "r1".into(),
        code: "ABCD".into(),
        name: "Room".into(),
        game_type: GameType::Gomoku,
        status: RoomStatus::Waiting,
        host_user_id: "u1".into(),
        host_username: "Alice".into(),
        player_count: 1,
        max_players: 2,
        spectator_count: 0,
        max_spectators: 20,
        allow_spectators: true,
        reconnect_grace_secs: 180,
        progress: Some("第 1 手".into()),
        timer: TimerConfig::default(),
    };
    assert_rust_json_matches_ts_interface(
        &ts_source,
        "RoomSummary",
        &serde_json::to_value(&summary).unwrap(),
    );

    // 2. RoomSnapshot
    let snapshot = RoomSnapshot {
        id: "r1".into(),
        code: "ABCD".into(),
        name: "Room".into(),
        game_type: GameType::Gomoku,
        status: RoomStatus::Waiting,
        host_user_id: "u1".into(),
        allow_spectators: true,
        reconnect_grace_secs: 180,
        viewer: Viewer::Player { seat: 0 },
        seats: vec![SeatInfo {
            seat: 0,
            user_id: Some("u1".into()),
            username: Some("Alice".into()),
            ready: false,
            connected: true,
        }],
        spectators: vec![],
        pause: None,
        clock: ClockSnapshot {
            config: TimerConfig::default(),
            bank_remaining_ms: vec![None, None],
            turn_remaining_ms: vec![None, None],
            paused: true,
        },
        game: None,
        outcome: None,
        last_match_id: None,
        seq: 1,
    };
    assert_rust_json_matches_ts_interface(
        &ts_source,
        "RoomSnapshot",
        &serde_json::to_value(&snapshot).unwrap(),
    );

    // 3. Replay & Match History DTOs
    let replay_step = ReplayStep {
        step: 0,
        elapsed_ms: 0,
        actor_seat: None,
        actor_name: None,
        kind: "match_start".into(),
        action: None,
        summary: "开局".into(),
        events: vec![],
        view: json!({}),
    };
    assert_rust_json_matches_ts_interface(
        &ts_source,
        "ReplayStep",
        &serde_json::to_value(&replay_step).unwrap(),
    );
    let match_summary = MatchSummaryItem {
        id: "m1".into(),
        room_code: "ABCD".into(),
        game_type: GameType::Gomoku,
        players: vec![MatchPlayerEntry {
            seat: 0,
            user_id: Some("u1".into()),
            username: Some("Alice".into()),
        }],
        outcome: game_server::games::GameOutcome {
            winners: vec![0],
            is_draw: false,
            voided: false,
            reason: "five_in_a_row".into(),
            scores: None,
        },
        step_count: 10,
        finished_at: "2026-12-06T00:00:00Z".into(),
    };
    assert_rust_json_matches_ts_interface(
        &ts_source,
        "MatchSummaryItem",
        &serde_json::to_value(&match_summary).unwrap(),
    );
    let match_detail = MatchReplayDetail {
        id: "m1".into(),
        room_code: "ABCD".into(),
        game_type: GameType::Gomoku,
        players: match_summary.players.clone(),
        outcome: match_summary.outcome.clone(),
        steps: vec![replay_step],
        finished_at: match_summary.finished_at.clone(),
    };
    assert_rust_json_matches_ts_interface(
        &ts_source,
        "MatchReplayDetail",
        &serde_json::to_value(&match_detail).unwrap(),
    );

    // 4. All 5 Game Views (Player + Spectator + Replay views)
    for (gt, ts_iface) in [
        (GameType::Gomoku, "GomokuView"),
        (GameType::Xiangqi, "XiangqiView"),
        (GameType::Doudizhu3, "DoudizhuView"),
        (GameType::Doudizhu4, "DoudizhuView"),
        (GameType::Junqi, "JunqiView"),
    ] {
        let engine = GameEngine::new(gt);
        assert_rust_json_matches_ts_interface(
            &ts_source,
            ts_iface,
            &engine.view_json(Viewer::Player { seat: 0 }),
        );
        assert_rust_json_matches_ts_interface(
            &ts_source,
            ts_iface,
            &engine.view_json(Viewer::Spectator),
        );
        assert_rust_json_matches_ts_interface(&ts_source, ts_iface, &engine.replay_view_json());
    }
}

#[test]
fn frontend_action_payload_shapes_deserialize_into_rust_engines() {
    // Verify canonical frontend wire action JSON never fails with InvalidPayload
    let cases: &[(GameType, Value)] = &[
        (GameType::Gomoku, json!({ "action": "place", "row": 7, "col": 7 })),
        (GameType::Gomoku, json!({ "action": "pass" })),
        (GameType::Gomoku, json!({ "action": "offer_draw" })),
        (GameType::Gomoku, json!({ "action": "resign" })),
        (GameType::Xiangqi, json!({ "action": "move", "from": [7, 1], "to": [7, 4] })),
        (GameType::Xiangqi, json!({ "action": "offer_draw" })),
        (GameType::Xiangqi, json!({ "action": "resign" })),
        (GameType::Doudizhu3, json!({ "action": "bid", "score": 0 })),
        (GameType::Doudizhu3, json!({ "action": "double", "double": false })),
        (GameType::Doudizhu3, json!({ "action": "pass" })),
        (GameType::Doudizhu4, json!({ "action": "bid", "score": 1 })),
        (GameType::Doudizhu4, json!({ "action": "pass" })),
        (GameType::Junqi, json!({ "action": "load_preset", "preset": "standard" })),
        (GameType::Junqi, json!({ "action": "confirm_setup" })),
        (GameType::Junqi, json!({ "action": "skip" })),
        (GameType::Junqi, json!({ "action": "surrender" })),
    ];

    for (gt, payload) in cases {
        let mut engine = GameEngine::new(*gt);
        if let Err(game_server::games::GameError::InvalidPayload(msg)) =
            engine.apply_json(0, payload.clone())
        {
            panic!("{gt:?} rejected valid wire payload {payload} as InvalidPayload: {msg}");
        }
    }
}
