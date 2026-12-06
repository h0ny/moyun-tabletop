use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::games::{GameEvent, GameOutcome, GameType, Seat, TimerConfig, Viewer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomStatus {
    Waiting,
    Playing,
    Paused,
    Finished,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeatInfo {
    pub seat: Seat,
    pub user_id: Option<String>,
    pub username: Option<String>,
    pub ready: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpectatorInfo {
    pub user_id: String,
    pub username: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PauseInfo {
    pub disconnected_seat: Seat,
    pub username: String,
    pub remaining_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClockSnapshot {
    pub config: TimerConfig,
    /// Per-seat remaining bank milliseconds (if total_secs configured)
    pub bank_remaining_ms: Vec<Option<u64>>,
    /// Per-seat active turn/setup countdown remaining milliseconds
    pub turn_remaining_ms: Vec<Option<u64>>,
    pub paused: bool,
}

fn default_allow_spectators() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub game_type: GameType,
    pub status: RoomStatus,
    pub host_user_id: String,
    pub host_username: String,
    pub player_count: usize,
    pub max_players: usize,
    pub spectator_count: usize,
    pub max_spectators: usize,
    pub allow_spectators: bool,
    pub reconnect_grace_secs: u64,
    pub progress: Option<String>,
    pub timer: TimerConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomSnapshot {
    pub id: String,
    pub code: String,
    pub name: String,
    pub game_type: GameType,
    pub status: RoomStatus,
    pub host_user_id: String,
    pub allow_spectators: bool,
    pub reconnect_grace_secs: u64,
    pub viewer: Viewer,
    pub seats: Vec<SeatInfo>,
    pub spectators: Vec<SpectatorInfo>,
    pub pause: Option<PauseInfo>,
    pub clock: ClockSnapshot,
    pub game: Option<Value>,
    pub outcome: Option<GameOutcome>,
    pub last_match_id: Option<String>,
    pub seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplayStep {
    pub step: u32,
    pub elapsed_ms: u64,
    pub actor_seat: Option<Seat>,
    pub actor_name: Option<String>,
    pub kind: String,
    pub action: Option<Value>,
    pub summary: String,
    pub events: Vec<GameEvent>,
    pub view: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchPlayerEntry {
    pub seat: Seat,
    pub user_id: Option<String>,
    pub username: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchSummaryItem {
    pub id: String,
    pub room_code: String,
    pub game_type: GameType,
    pub players: Vec<MatchPlayerEntry>,
    pub outcome: GameOutcome,
    pub step_count: usize,
    pub finished_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchReplayDetail {
    pub id: String,
    pub room_code: String,
    pub game_type: GameType,
    pub players: Vec<MatchPlayerEntry>,
    pub outcome: GameOutcome,
    pub steps: Vec<ReplayStep>,
    pub finished_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ClientMessage {
    Ready { ready: bool },
    Start,
    Leave,
    SwitchSeat { seat: Seat },
    Kick { seat: Seat },
    Rematch,
    Action(Value),
    Ping,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Snapshot {
        seq: u64,
        payload: RoomSnapshot,
    },
    Event {
        seq: u64,
        payload: RoomEventPayload,
    },
    Error {
        payload: ErrorPayload,
    },
    Pong,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomEventPayload {
    pub events: Vec<GameEvent>,
    pub snapshot: RoomSnapshot,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateRoomRequest {
    pub name: Option<String>,
    pub game_type: GameType,
    pub timer: Option<TimerConfig>,
    #[serde(default = "default_allow_spectators")]
    pub allow_spectators: bool,
    pub reconnect_grace_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserPublic {
    pub id: String,
    pub username: String,
}
