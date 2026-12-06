//! Executable Rust <-> TypeScript wire contract parity check.
//! Replaces manual markdown protocol tables by verifying that every serialized Rust DTO key
//! exists on the corresponding TypeScript interface in `web/src/core/types.ts`, and that
//! every documented frontend action JSON payload deserializes cleanly into Rust.

use std::collections::{BTreeSet, HashSet};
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

    // 4. All 7 Game Views (Player + Spectator + Replay views)
    for (gt, ts_iface) in [
        (GameType::Gomoku, "GomokuView"),
        (GameType::Xiangqi, "XiangqiView"),
        (GameType::Chess, "ChessView"),
        (GameType::Doudizhu3, "DoudizhuView"),
        (GameType::Doudizhu4, "DoudizhuView"),
        (GameType::Junqi, "JunqiView"),
        (GameType::Junqi2, "JunqiView"),
    ] {
        let engine = GameEngine::new(gt);
        let player_v = engine.view_json(Viewer::Player { seat: 0 });
        let spec_v = engine.view_json(Viewer::Spectator);
        let replay_v = engine.replay_view_json();
        assert_rust_json_matches_ts_interface(&ts_source, ts_iface, &player_v);
        assert_rust_json_matches_ts_interface(&ts_source, ts_iface, &spec_v);
        assert_rust_json_matches_ts_interface(&ts_source, ts_iface, &replay_v);

        let spec_keys: BTreeSet<&str> = spec_v
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let replay_keys: BTreeSet<&str> = replay_v
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            spec_keys, replay_keys,
            "{gt:?}: replay_view_json keys drifted from view_json keys"
        );
    }
}

fn pascal_to_snake(name: &str) -> String {
    let mut out = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.extend(ch.to_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn extract_rust_enum_variants(rust_src: &str, enum_name: &str) -> BTreeSet<String> {
    let header = format!("pub enum {enum_name} {{");
    let enum_start = rust_src
        .find(&header)
        .unwrap_or_else(|| panic!("Rust enum `{enum_name}` not found"));
    let enum_rest = &rust_src[enum_start + header.len()..];
    let mut depth = 1usize;
    let mut enum_end = 0usize;
    for (idx, ch) in enum_rest.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    enum_end = idx;
                    break;
                }
            }
            _ => {}
        }
    }
    let enum_body = &enum_rest[..enum_end];
    let mut variants = BTreeSet::new();
    let mut nested = 0usize;
    for line in enum_body.lines() {
        let trimmed = line.trim();
        if nested == 0 && !trimmed.is_empty() && !trimmed.starts_with("//") && !trimmed.starts_with('#') {
            let ident: String = trimmed
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !ident.is_empty() && ident.chars().next().is_some_and(char::is_uppercase) {
                variants.insert(pascal_to_snake(&ident));
            }
        }
        nested = nested
            .saturating_add(line.matches('{').count())
            .saturating_sub(line.matches('}').count());
    }
    variants
}

fn extract_ts_tagged_union_variants(ts_src: &str, type_name: &str) -> BTreeSet<String> {
    let header = format!("export type {type_name} =");
    let ts_start = ts_src
        .find(&header)
        .unwrap_or_else(|| panic!("TS union `{type_name}` not found"));
    let ts_rest = &ts_src[ts_start..];
    let ts_end = ts_rest.find(";\n").unwrap_or(ts_rest.len());
    let ts_block = &ts_rest[..ts_end];
    let mut variants = BTreeSet::new();
    for part in ts_block.split("type: '").skip(1) {
        if let Some(tag) = part.split('\'').next() {
            variants.insert(tag.to_string());
        }
    }
    variants
}

fn extract_ts_string_union_variants(ts_src: &str, type_name: &str) -> BTreeSet<String> {
    let header = format!("export type {type_name} =");
    let ts_start = ts_src
        .find(&header)
        .unwrap_or_else(|| panic!("TS union `{type_name}` not found"));
    let ts_rest = &ts_src[ts_start + header.len()..];
    let ts_end = ts_rest.find(";\n").unwrap_or(ts_rest.len());
    let ts_block = &ts_rest[..ts_end];
    let mut variants = BTreeSet::new();
    for part in ts_block.split('\'').skip(1).step_by(2) {
        if !part.is_empty() {
            variants.insert(part.to_string());
        }
    }
    variants
}

#[test]
fn client_and_server_message_and_game_type_variants_match_typescript_bidirectionally() {
    let proto_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/protocol.rs");
    let proto_src = std::fs::read_to_string(&proto_path).expect("read protocol.rs");
    let games_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/games/mod.rs");
    let games_src = std::fs::read_to_string(&games_path).expect("read games/mod.rs");
    let ts_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/src/core/types.ts");
    let ts_src = std::fs::read_to_string(&ts_path).expect("read types.ts");

    assert_eq!(
        extract_rust_enum_variants(&proto_src, "ClientMessage"),
        extract_ts_tagged_union_variants(&ts_src, "ClientMessage"),
        "ClientMessage wire variants drifted between server/src/protocol.rs and web/src/core/types.ts"
    );

    assert_eq!(
        extract_rust_enum_variants(&proto_src, "ServerMessage"),
        extract_ts_tagged_union_variants(&ts_src, "ServerMessage"),
        "ServerMessage wire variants drifted between server/src/protocol.rs and web/src/core/types.ts"
    );

    assert_eq!(
        extract_rust_enum_variants(&games_src, "GameType"),
        extract_ts_string_union_variants(&ts_src, "GameType"),
        "GameType variants drifted between server/src/games/mod.rs and web/src/core/types.ts"
    );
}

#[test]
fn config_env_vars_match_readme_env_table() {
    let config_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/config.rs");
    let config_src = std::fs::read_to_string(&config_path).expect("read config.rs");
    let readme_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../README.md");
    let readme_src = std::fs::read_to_string(&readme_path).expect("read README.md");

    let mut code_envs = BTreeSet::new();
    for line in config_src.lines() {
        for needle in [
            "std::env::var(\"",
            "parse_u16_env(\"",
            "parse_u64_clamped_env(\"",
            "parse_env_bool(\"",
        ] {
            if let Some(idx) = line.find(needle) {
                let rest = &line[idx + needle.len()..];
                if let Some(end) = rest.find('"') {
                    let var = &rest[..end];
                    if !var.is_empty()
                        && var
                            .chars()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                    {
                        code_envs.insert(var.to_string());
                    }
                }
            }
        }
    }

    let env_section = readme_src
        .split("## 环境变量说明")
        .nth(1)
        .expect("README.md missing `## 环境变量说明` section");
    let env_block = env_section.split("\n## ").next().unwrap_or(env_section);
    let mut doc_envs = BTreeSet::new();
    for line in env_block.lines() {
        let trimmed = line.trim();
        if let Some(after_pipe) = trimmed.strip_prefix("| `") {
            if let Some(var) = after_pipe.split('`').next() {
                if !var.is_empty()
                    && var
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                {
                    doc_envs.insert(var.to_string());
                }
            }
        }
    }

    assert_eq!(
        code_envs, doc_envs,
        "Environment variables drifted between server/src/config.rs and README.md `## 环境变量说明`"
    );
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
        (GameType::Chess, json!({ "action": "move", "from": [6, 4], "to": [4, 4] })),
        (GameType::Chess, json!({ "action": "offer_draw" })),
        (GameType::Chess, json!({ "action": "resign" })),
        (GameType::Doudizhu3, json!({ "action": "bid", "score": 0 })),
        (GameType::Doudizhu3, json!({ "action": "double", "double": false })),
        (GameType::Doudizhu3, json!({ "action": "pass" })),
        (GameType::Doudizhu4, json!({ "action": "bid", "score": 1 })),
        (GameType::Doudizhu4, json!({ "action": "pass" })),
        (GameType::Junqi, json!({ "action": "load_preset", "preset": "standard" })),
        (GameType::Junqi, json!({ "action": "confirm_setup" })),
        (GameType::Junqi, json!({ "action": "skip" })),
        (GameType::Junqi, json!({ "action": "surrender" })),
        (GameType::Junqi2, json!({ "action": "load_preset", "preset": "defensive" })),
        (GameType::Junqi2, json!({ "action": "confirm_setup" })),
        (GameType::Junqi2, json!({ "action": "skip" })),
        (GameType::Junqi2, json!({ "action": "surrender" })),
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
