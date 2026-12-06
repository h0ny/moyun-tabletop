pub mod chess;
pub mod doudizhu3;
pub mod doudizhu4;
pub mod gomoku;
pub mod junqi;
pub mod junqi2;
pub mod xiangqi;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub type Seat = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameType {
    Gomoku,
    Xiangqi,
    Chess,
    Doudizhu3,
    Doudizhu4,
    Junqi,
    Junqi2,
}

impl GameType {
    pub fn player_count(self) -> usize {
        match self {
            Self::Gomoku | Self::Xiangqi | Self::Chess | Self::Junqi2 => 2,
            Self::Doudizhu3 => 3,
            Self::Doudizhu4 | Self::Junqi => 4,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Gomoku => "五子棋",
            Self::Xiangqi => "中国象棋",
            Self::Chess => "国际象棋",
            Self::Doudizhu3 => "斗地主（三人）",
            Self::Doudizhu4 => "斗地主（四人两副牌）",
            Self::Junqi => "四国军棋",
            Self::Junqi2 => "双人军棋",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gomoku => "gomoku",
            Self::Xiangqi => "xiangqi",
            Self::Chess => "chess",
            Self::Doudizhu3 => "doudizhu3",
            Self::Doudizhu4 => "doudizhu4",
            Self::Junqi => "junqi",
            Self::Junqi2 => "junqi2",
        }
    }

    pub fn default_timer(self) -> TimerConfig {
        match self {
            Self::Junqi | Self::Junqi2 => TimerConfig {
                per_move_secs: Some(30),
                total_secs: None,
                increment_secs: None,
                setup_secs: Some(120),
            },
            _ => TimerConfig {
                per_move_secs: None,
                total_secs: None,
                increment_secs: None,
                setup_secs: None,
            },
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TimerConfig {
    pub per_move_secs: Option<u32>,
    pub total_secs: Option<u32>,
    pub increment_secs: Option<u32>,
    pub setup_secs: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Viewer {
    Player { seat: Seat },
    Spectator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Setup,
    Playing,
    Finished,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameEvent {
    pub kind: String,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameOutcome {
    pub winners: Vec<Seat>,
    pub is_draw: bool,
    pub voided: bool,
    pub reason: String,
    pub scores: Option<Vec<i32>>,
}

#[derive(Debug, Error, Clone, Serialize, Deserialize)]
pub enum GameError {
    #[error("not your turn")]
    NotYourTurn,
    #[error("invalid phase: {0}")]
    InvalidPhase(String),
    #[error("invalid seat: {0}")]
    InvalidSeat(Seat),
    #[error("illegal move: {0}")]
    IllegalMove(String),
    #[error("invalid action payload: {0}")]
    InvalidPayload(String),
    #[error("game already finished")]
    AlreadyFinished,
}

pub trait Game: Send + Sync {
    type Action: serde::de::DeserializeOwned + Send;
    type View: Serialize;

    fn apply(&mut self, seat: Seat, action: Self::Action) -> Result<Vec<GameEvent>, GameError>;
    fn on_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError>;
    fn on_disconnect_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError>;
    fn view(&self, viewer: Viewer) -> Self::View;
    fn phase(&self) -> Phase;
    fn current_turn(&self) -> Option<Seat>;
    fn active_timer_seats(&self) -> Vec<Seat> {
        self.current_turn().into_iter().collect()
    }
    fn is_seat_eliminated(&self, _seat: Seat) -> bool {
        false
    }
    fn outcome(&self) -> Option<GameOutcome>;
}

#[allow(clippy::large_enum_variant)]
pub enum GameEngine {
    Gomoku(gomoku::GomokuGame),
    Xiangqi(xiangqi::XiangqiGame),
    Chess(chess::ChessGame),
    Doudizhu3(doudizhu3::Doudizhu3Game),
    Doudizhu4(doudizhu4::Doudizhu4Game),
    Junqi(junqi::JunqiGame),
    Junqi2(junqi2::Junqi2Game),
}

impl GameEngine {
    pub fn new(game_type: GameType) -> Self {
        match game_type {
            GameType::Gomoku => Self::Gomoku(gomoku::GomokuGame::new()),
            GameType::Xiangqi => Self::Xiangqi(xiangqi::XiangqiGame::new()),
            GameType::Chess => Self::Chess(chess::ChessGame::new()),
            GameType::Doudizhu3 => Self::Doudizhu3(doudizhu3::Doudizhu3Game::new()),
            GameType::Doudizhu4 => Self::Doudizhu4(doudizhu4::Doudizhu4Game::new()),
            GameType::Junqi => Self::Junqi(junqi::JunqiGame::new()),
            GameType::Junqi2 => Self::Junqi2(junqi2::Junqi2Game::new()),
        }
    }

    pub fn apply_json(&mut self, seat: Seat, payload: Value) -> Result<Vec<GameEvent>, GameError> {
        match self {
            Self::Gomoku(g) => {
                let action = serde_json::from_value(payload)
                    .map_err(|e| GameError::InvalidPayload(e.to_string()))?;
                g.apply(seat, action)
            }
            Self::Xiangqi(g) => {
                let action = serde_json::from_value(payload)
                    .map_err(|e| GameError::InvalidPayload(e.to_string()))?;
                g.apply(seat, action)
            }
            Self::Chess(g) => {
                let action = serde_json::from_value(payload)
                    .map_err(|e| GameError::InvalidPayload(e.to_string()))?;
                g.apply(seat, action)
            }
            Self::Doudizhu3(g) => {
                let action = serde_json::from_value(payload)
                    .map_err(|e| GameError::InvalidPayload(e.to_string()))?;
                g.apply(seat, action)
            }
            Self::Doudizhu4(g) => {
                let action = serde_json::from_value(payload)
                    .map_err(|e| GameError::InvalidPayload(e.to_string()))?;
                g.apply(seat, action)
            }
            Self::Junqi(g) => {
                let action = serde_json::from_value(payload)
                    .map_err(|e| GameError::InvalidPayload(e.to_string()))?;
                g.apply(seat, action)
            }
            Self::Junqi2(g) => {
                let action = serde_json::from_value(payload)
                    .map_err(|e| GameError::InvalidPayload(e.to_string()))?;
                g.apply(seat, action)
            }
        }
    }

    pub fn on_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        match self {
            Self::Gomoku(g) => g.on_timeout(seat),
            Self::Xiangqi(g) => g.on_timeout(seat),
            Self::Chess(g) => g.on_timeout(seat),
            Self::Doudizhu3(g) => g.on_timeout(seat),
            Self::Doudizhu4(g) => g.on_timeout(seat),
            Self::Junqi(g) => g.on_timeout(seat),
            Self::Junqi2(g) => g.on_timeout(seat),
        }
    }

    pub fn on_disconnect_timeout(&mut self, seat: Seat) -> Result<Vec<GameEvent>, GameError> {
        match self {
            Self::Gomoku(g) => g.on_disconnect_timeout(seat),
            Self::Xiangqi(g) => g.on_disconnect_timeout(seat),
            Self::Chess(g) => g.on_disconnect_timeout(seat),
            Self::Doudizhu3(g) => g.on_disconnect_timeout(seat),
            Self::Doudizhu4(g) => g.on_disconnect_timeout(seat),
            Self::Junqi(g) => g.on_disconnect_timeout(seat),
            Self::Junqi2(g) => g.on_disconnect_timeout(seat),
        }
    }

    pub fn view_json(&self, viewer: Viewer) -> Value {
        match self {
            Self::Gomoku(g) => serde_json::to_value(g.view(viewer)).expect("serialize gomoku view"),
            Self::Xiangqi(g) => serde_json::to_value(g.view(viewer)).expect("serialize xiangqi view"),
            Self::Chess(g) => serde_json::to_value(g.view(viewer)).expect("serialize chess view"),
            Self::Doudizhu3(g) => serde_json::to_value(g.view(viewer)).expect("serialize doudizhu3 view"),
            Self::Doudizhu4(g) => serde_json::to_value(g.view(viewer)).expect("serialize doudizhu4 view"),
            Self::Junqi(g) => serde_json::to_value(g.view(viewer)).expect("serialize junqi view"),
            Self::Junqi2(g) => serde_json::to_value(g.view(viewer)).expect("serialize junqi2 view"),
        }
    }

    /// Omniscient view used strictly for post-game replay recording (never sent during live play).
    pub fn replay_view_json(&self) -> Value {
        match self {
            Self::Gomoku(g) => {
                serde_json::to_value(g.view(Viewer::Spectator)).expect("serialize gomoku replay")
            }
            Self::Xiangqi(g) => {
                serde_json::to_value(g.view(Viewer::Spectator)).expect("serialize xiangqi replay")
            }
            Self::Chess(g) => {
                serde_json::to_value(g.view(Viewer::Spectator)).expect("serialize chess replay")
            }
            Self::Doudizhu3(g) => {
                serde_json::to_value(g.replay_view()).expect("serialize doudizhu3 replay")
            }
            Self::Doudizhu4(g) => {
                serde_json::to_value(g.replay_view()).expect("serialize doudizhu4 replay")
            }
            Self::Junqi(g) => {
                serde_json::to_value(g.replay_view()).expect("serialize junqi replay")
            }
            Self::Junqi2(g) => {
                serde_json::to_value(g.replay_view()).expect("serialize junqi2 replay")
            }
        }
    }

    pub fn phase(&self) -> Phase {
        match self {
            Self::Gomoku(g) => g.phase(),
            Self::Xiangqi(g) => g.phase(),
            Self::Chess(g) => g.phase(),
            Self::Doudizhu3(g) => g.phase(),
            Self::Doudizhu4(g) => g.phase(),
            Self::Junqi(g) => g.phase(),
            Self::Junqi2(g) => g.phase(),
        }
    }

    pub fn current_turn(&self) -> Option<Seat> {
        match self {
            Self::Gomoku(g) => g.current_turn(),
            Self::Xiangqi(g) => g.current_turn(),
            Self::Chess(g) => g.current_turn(),
            Self::Doudizhu3(g) => g.current_turn(),
            Self::Doudizhu4(g) => g.current_turn(),
            Self::Junqi(g) => g.current_turn(),
            Self::Junqi2(g) => g.current_turn(),
        }
    }

    pub fn active_timer_seats(&self) -> Vec<Seat> {
        match self {
            Self::Gomoku(g) => g.active_timer_seats(),
            Self::Xiangqi(g) => g.active_timer_seats(),
            Self::Chess(g) => g.active_timer_seats(),
            Self::Doudizhu3(g) => g.active_timer_seats(),
            Self::Doudizhu4(g) => g.active_timer_seats(),
            Self::Junqi(g) => g.active_timer_seats(),
            Self::Junqi2(g) => g.active_timer_seats(),
        }
    }

    pub fn is_seat_eliminated(&self, seat: Seat) -> bool {
        match self {
            Self::Gomoku(g) => g.is_seat_eliminated(seat),
            Self::Xiangqi(g) => g.is_seat_eliminated(seat),
            Self::Chess(g) => g.is_seat_eliminated(seat),
            Self::Doudizhu3(g) => g.is_seat_eliminated(seat),
            Self::Doudizhu4(g) => g.is_seat_eliminated(seat),
            Self::Junqi(g) => g.is_seat_eliminated(seat),
            Self::Junqi2(g) => g.is_seat_eliminated(seat),
        }
    }

    pub fn outcome(&self) -> Option<GameOutcome> {
        match self {
            Self::Gomoku(g) => g.outcome(),
            Self::Xiangqi(g) => g.outcome(),
            Self::Chess(g) => g.outcome(),
            Self::Doudizhu3(g) => g.outcome(),
            Self::Doudizhu4(g) => g.outcome(),
            Self::Junqi(g) => g.outcome(),
            Self::Junqi2(g) => g.outcome(),
        }
    }

    /// Public, hidden-info-safe live progress summary for lobby room cards and spectator headers.
    pub fn progress_label(&self) -> String {
        let view = self.view_json(Viewer::Spectator);
        match self {
            Self::Gomoku(_) => {
                let moves = view["move_count"].as_u64().unwrap_or(0);
                format!("第 {moves} 手")
            }
            Self::Xiangqi(_) => {
                let moves = view["move_count"].as_u64().unwrap_or(0);
                let in_check = !view["in_check"].is_null();
                if in_check {
                    format!("第 {moves} 回合 · 将军")
                } else {
                    format!("第 {moves} 回合")
                }
            }
            Self::Chess(_) => {
                let moves = view["move_count"].as_u64().unwrap_or(0);
                let in_check = !view["in_check"].is_null();
                if in_check {
                    format!("第 {moves} 着 · 将军")
                } else {
                    format!("第 {moves} 着")
                }
            }
            Self::Doudizhu3(_) | Self::Doudizhu4(_) => {
                let stage = view["stage"].as_str().unwrap_or("playing");
                match stage {
                    "bidding" => "叫分阶段".to_string(),
                    "doubling" | "redoubling" => "加倍阶段".to_string(),
                    "finished" => "本局已结束".to_string(),
                    _ => {
                        let counts: Vec<String> = view["hand_counts"]
                            .as_array()
                            .map(|arr| {
                                arr.iter()
                                    .map(|v| v.as_u64().unwrap_or(0).to_string())
                                    .collect()
                            })
                            .unwrap_or_default();
                        if counts.is_empty() {
                            "出牌中".to_string()
                        } else {
                            format!("出牌中 · 剩 {} 张", counts.join("/"))
                        }
                    }
                }
            }
            Self::Junqi(_) | Self::Junqi2(_) => {
                let total_seats = if matches!(self, Self::Junqi(_)) { 4 } else { 2 };
                let stage = view["stage"].as_str().unwrap_or("setup");
                match stage {
                    "setup" => {
                        let ready = view["setup_ready"]
                            .as_array()
                            .map(|a| a.iter().filter(|v| v.as_bool() == Some(true)).count())
                            .unwrap_or(0);
                        format!("布阵中 ({ready}/{total_seats})")
                    }
                    "finished" => "本局已结束".to_string(),
                    _ => {
                        let plies = view["total_plies"].as_u64().unwrap_or(0);
                        let alive = view["eliminated"]
                            .as_array()
                            .map(|a| a.iter().filter(|v| v.as_bool() == Some(false)).count())
                            .unwrap_or(total_seats);
                        format!("第 {plies} 步 · 存活 {alive}/{total_seats}")
                    }
                }
            }
        }
    }
}
