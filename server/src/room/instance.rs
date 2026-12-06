use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::db::MatchRecord;
use crate::games::{GameEngine, GameEvent, GameOutcome, GameType, Phase, Seat, TimerConfig, Viewer};
use crate::protocol::{
    ErrorPayload, PauseInfo, ReplayStep, RoomEventPayload, RoomSnapshot, RoomStatus, RoomSummary,
    SeatInfo, ServerMessage, SpectatorInfo, UserPublic,
};

use super::clock::RoomClock;

pub const MAX_SPECTATORS: usize = 20;
pub const MAX_REPLAY_STEPS: usize = 2000;

#[derive(Debug, Clone)]
pub struct PersistedMatch {
    pub record: MatchRecord,
    pub allow_spectators: bool,
    pub step_count: usize,
}

#[derive(Debug)]
pub struct ClientConn {
    pub conn_id: u64,
    pub user_id: String,
    pub username: String,
    pub viewer: Viewer,
    pub tx: mpsc::Sender<ServerMessage>,
}

pub struct Room {
    pub id: String,
    pub code: String,
    pub name: String,
    pub game_type: GameType,
    pub status: RoomStatus,
    pub host_user_id: String,
    pub host_username: String,
    pub allow_spectators: bool,
    pub seats: Vec<SeatInfo>,
    pub spectators: Vec<SpectatorInfo>,
    pub clock: RoomClock,
    pub game: Option<GameEngine>,
    pub outcome: Option<GameOutcome>,
    pub pause: Option<PauseInfo>,
    pub seq: u64,

    pub pause_grace: Duration,
    pub empty_ttl: Duration,
    pub empty_since: Option<Instant>,
    pub all_disconnected_since: Option<Instant>,
    pub match_roster_json: Option<String>,
    pub match_roster_names: Vec<String>,
    pub match_started_at: Option<Instant>,
    pub replay_steps: Vec<ReplayStep>,
    pub last_match_id: Option<String>,
    pub disconnect_deadlines: HashMap<Seat, Instant>,
    pub forfeited_seats: HashSet<Seat>,
    pub connections: HashMap<u64, ClientConn>,
    next_conn_id: u64,
}

pub struct RoomConfig {
    pub id: String,
    pub code: String,
    pub name: String,
    pub game_type: GameType,
    pub timer: TimerConfig,
    pub allow_spectators: bool,
    pub pause_grace: Duration,
    pub empty_ttl: Duration,
}

impl Room {
    pub fn new(cfg: RoomConfig, host: UserPublic) -> Self {
        let max_players = cfg.game_type.player_count();
        let mut seats = Vec::with_capacity(max_players);
        for seat in 0..max_players {
            if seat == 0 {
                seats.push(SeatInfo {
                    seat,
                    user_id: Some(host.id.clone()),
                    username: Some(host.username.clone()),
                    ready: false,
                    connected: false,
                });
            } else {
                seats.push(SeatInfo {
                    seat,
                    user_id: None,
                    username: None,
                    ready: false,
                    connected: false,
                });
            }
        }

        Self {
            id: cfg.id,
            code: cfg.code,
            name: cfg.name,
            game_type: cfg.game_type,
            status: RoomStatus::Waiting,
            host_user_id: host.id,
            host_username: host.username,
            allow_spectators: cfg.allow_spectators,
            seats,
            spectators: Vec::new(),
            clock: RoomClock::new(cfg.timer, max_players),
            game: None,
            outcome: None,
            pause: None,
            seq: 0,
            pause_grace: cfg.pause_grace,
            empty_ttl: cfg.empty_ttl,
            empty_since: None,
            all_disconnected_since: Some(Instant::now()),
            match_roster_json: None,
            match_roster_names: Vec::new(),
            match_started_at: None,
            replay_steps: Vec::new(),
            last_match_id: None,
            disconnect_deadlines: HashMap::new(),
            forfeited_seats: HashSet::new(),
            connections: HashMap::new(),
            next_conn_id: 1,
        }
    }

    pub fn summary(&self) -> RoomSummary {
        let player_count = self.seats.iter().filter(|s| s.user_id.is_some()).count();
        RoomSummary {
            id: self.id.clone(),
            code: self.code.clone(),
            name: self.name.clone(),
            game_type: self.game_type,
            status: self.status,
            host_user_id: self.host_user_id.clone(),
            host_username: self.host_username.clone(),
            player_count,
            max_players: self.seats.len(),
            spectator_count: self.spectators.len(),
            max_spectators: MAX_SPECTATORS,
            allow_spectators: self.allow_spectators,
            reconnect_grace_secs: self.pause_grace.as_secs(),
            progress: self.game.as_ref().map(GameEngine::progress_label),
            timer: self.clock.snapshot().config,
        }
    }

    pub fn seat_of_user(&self, user_id: &str) -> Option<Seat> {
        self.seats
            .iter()
            .position(|s| s.user_id.as_deref() == Some(user_id))
    }

    pub fn is_spectator(&self, user_id: &str) -> bool {
        self.spectators.iter().any(|s| s.user_id == user_id)
    }

    pub fn is_participant(&self, user_id: &str) -> bool {
        self.seat_of_user(user_id).is_some()
            || self.is_spectator(user_id)
            || self.host_user_id == user_id
    }

    pub fn is_empty(&self) -> bool {
        self.seats.iter().all(|s| s.user_id.is_none())
    }

    pub fn should_destroy(&self) -> bool {
        if self
            .empty_since
            .is_some_and(|since| since.elapsed() >= self.empty_ttl)
        {
            return true;
        }
        matches!(self.status, RoomStatus::Waiting | RoomStatus::Finished)
            && self
                .all_disconnected_since
                .is_some_and(|since| since.elapsed() >= self.empty_ttl)
    }

    pub fn join_seat(&mut self, user: &UserPublic) -> Result<Seat, (&'static str, &'static str)> {
        if let Some(existing) = self.seat_of_user(&user.id) {
            return Ok(existing);
        }

        if self.status != RoomStatus::Waiting {
            return Err(("room_in_progress", "对局已开始，无法入座"));
        }

        let Some(empty_seat) = self.seats.iter().position(|s| s.user_id.is_none()) else {
            return Err(("room_full", "房间座位已满"));
        };

        // If previously spectating, promote to seated player.
        self.spectators.retain(|s| s.user_id != user.id);

        let had_no_host = self.seats.iter().all(|s| s.user_id.is_none());
        self.seats[empty_seat].user_id = Some(user.id.clone());
        self.seats[empty_seat].username = Some(user.username.clone());
        self.seats[empty_seat].ready = false;
        self.seats[empty_seat].connected = self.has_active_conn(&user.id);
        self.empty_since = None;

        if had_no_host {
            self.host_user_id = user.id.clone();
            self.host_username = user.username.clone();
        }

        // Update any active WS connections for this user to player viewer.
        for conn in self.connections.values_mut() {
            if conn.user_id == user.id {
                conn.viewer = Viewer::Player { seat: empty_seat };
            }
        }

        self.broadcast_snapshot();
        Ok(empty_seat)
    }

    pub fn join_spectator(&mut self, user: &UserPublic) -> Result<(), (&'static str, &'static str)> {
        if self.seat_of_user(&user.id).is_some() || self.is_spectator(&user.id) {
            return Ok(());
        }

        if !self.allow_spectators {
            return Err(("spectators_disabled", "该房间已关闭观战"));
        }

        if self.spectators.len() >= MAX_SPECTATORS {
            return Err(("spectators_full", "观战人数已达上限"));
        }

        self.spectators.push(SpectatorInfo {
            user_id: user.id.clone(),
            username: user.username.clone(),
        });

        self.broadcast_snapshot();
        Ok(())
    }

    pub fn register_connection(
        &mut self,
        user: &UserPublic,
        prefer_spectate: bool,
        tx: mpsc::Sender<ServerMessage>,
    ) -> Result<(u64, Viewer), (&'static str, &'static str)> {
        let viewer = if let Some(seat) = self.seat_of_user(&user.id) {
            self.seats[seat].connected = true;
            self.disconnect_deadlines.remove(&seat);

            if self.status == RoomStatus::Paused {
                self.pause = self.compute_pause_info();
                if self.pause.is_none() {
                    self.status = RoomStatus::Playing;
                    self.clock.set_paused(false);
                }
            }

            Viewer::Player { seat }
        } else {
            let _ = prefer_spectate;
            if !self.allow_spectators {
                return Err(("spectators_disabled", "该房间已关闭观战"));
            }
            if !self.is_spectator(&user.id) {
                if self.spectators.len() >= MAX_SPECTATORS {
                    return Err(("spectators_full", "观战人数已达上限"));
                }
                self.spectators.push(SpectatorInfo {
                    user_id: user.id.clone(),
                    username: user.username.clone(),
                });
            }
            Viewer::Spectator
        };

        let conn_id = self.next_conn_id;
        self.next_conn_id += 1;

        self.connections.insert(
            conn_id,
            ClientConn {
                conn_id,
                user_id: user.id.clone(),
                username: user.username.clone(),
                viewer,
                tx,
            },
        );
        self.all_disconnected_since = None;

        self.broadcast_snapshot();
        Ok((conn_id, viewer))
    }

    pub fn unregister_connection(&mut self, conn_id: u64) {
        let Some(removed) = self.connections.remove(&conn_id) else {
            return;
        };

        // Another active connection for the same user (e.g. fast page refresh) still exists.
        if self.has_active_conn(&removed.user_id) {
            return;
        }

        match self.seat_of_user(&removed.user_id) {
            Some(seat) => {
                self.seats[seat].connected = false;
                if self.status == RoomStatus::Waiting {
                    self.seats[seat].ready = false;
                }
                let already_eliminated = self
                    .game
                    .as_ref()
                    .is_some_and(|g| g.is_seat_eliminated(seat));
                if matches!(self.status, RoomStatus::Playing | RoomStatus::Paused)
                    && !self.forfeited_seats.contains(&seat)
                    && !already_eliminated
                {
                    let deadline = Instant::now() + self.pause_grace;
                    self.disconnect_deadlines.entry(seat).or_insert(deadline);
                    self.status = RoomStatus::Paused;
                    self.clock.set_paused(true);
                    self.pause = self.compute_pause_info();
                }
                if self.connections.is_empty() {
                    self.all_disconnected_since = Some(Instant::now());
                }
                self.broadcast_snapshot();
            }
            None => {
                let before = self.spectators.len();
                self.spectators.retain(|s| s.user_id != removed.user_id);
                if self.connections.is_empty() {
                    self.all_disconnected_since = Some(Instant::now());
                }
                if self.spectators.len() != before {
                    self.broadcast_snapshot();
                }
            }
        }
    }

    pub fn handle_ready(&mut self, conn_id: u64, ready: bool) {
        let Some(seat) = self.require_seated_player(conn_id) else {
            return;
        };

        if self.status != RoomStatus::Waiting {
            self.send_error(conn_id, "invalid_state", "当前状态不可更改准备状态");
            return;
        }

        self.seats[seat].ready = ready;
        self.broadcast_snapshot();
    }

    pub fn handle_kick(&mut self, conn_id: u64, target_seat: Seat) {
        let Some(caller_seat) = self.require_seated_player(conn_id) else {
            return;
        };

        if self.status != RoomStatus::Waiting {
            self.send_error(conn_id, "invalid_state", "对局进行中不可踢人");
            return;
        }

        if self.seats[caller_seat].user_id.as_deref() != Some(self.host_user_id.as_str()) {
            self.send_error(conn_id, "not_host", "只有房主可以请离玩家");
            return;
        }

        if target_seat >= self.seats.len() || target_seat == caller_seat {
            self.send_error(conn_id, "invalid_seat", "无法请离该座位");
            return;
        }

        let Some(target_uid) = self.seats[target_seat].user_id.clone() else {
            self.send_error(conn_id, "seat_empty", "该座位为空");
            return;
        };

        self.vacate_seat(target_seat);
        for conn in self.connections.values() {
            if conn.user_id == target_uid {
                let _ = conn.tx.try_send(ServerMessage::Error {
                    payload: ErrorPayload {
                        code: "kicked".to_string(),
                        message: "已被房主请离房间".to_string(),
                    },
                });
            }
        }
        self.connections.retain(|_, c| c.user_id != target_uid);
        if self.connections.is_empty() {
            self.all_disconnected_since = Some(Instant::now());
        }
        self.broadcast_snapshot();
    }

    pub fn handle_switch_seat(&mut self, conn_id: u64, target_seat: Seat) {
        let Some(current_seat) = self.require_seated_player(conn_id) else {
            return;
        };

        if self.status != RoomStatus::Waiting {
            self.send_error(conn_id, "invalid_state", "对局进行中不可换座");
            return;
        }

        if target_seat >= self.seats.len() {
            self.send_error(conn_id, "invalid_seat", "目标座位不存在");
            return;
        }

        if target_seat == current_seat {
            return;
        }

        if self.seats[target_seat].user_id.is_some() {
            self.send_error(conn_id, "seat_occupied", "目标座位已有人");
            return;
        }

        let user_id = self.seats[current_seat].user_id.take();
        let username = self.seats[current_seat].username.take();
        let connected = self.seats[current_seat].connected;
        self.seats[current_seat].ready = false;
        self.seats[current_seat].connected = false;

        self.seats[target_seat].user_id = user_id.clone();
        self.seats[target_seat].username = username;
        self.seats[target_seat].ready = false;
        self.seats[target_seat].connected = connected;

        if let Some(uid) = user_id {
            for conn in self.connections.values_mut() {
                if conn.user_id == uid {
                    conn.viewer = Viewer::Player { seat: target_seat };
                }
            }
        }

        self.broadcast_snapshot();
    }

    pub fn handle_start(&mut self, conn_id: u64) {
        let Some(seat) = self.require_seated_player(conn_id) else {
            return;
        };

        if self.status != RoomStatus::Waiting {
            self.send_error(conn_id, "invalid_state", "当前状态不可开始对局");
            return;
        }

        let Some(uid) = self.seats[seat].user_id.as_deref() else {
            return;
        };
        if uid != self.host_user_id {
            self.send_error(conn_id, "not_host", "只有房主可以开始对局");
            return;
        }

        if self.seats.iter().any(|s| s.user_id.is_none()) {
            self.send_error(conn_id, "seats_not_full", "座位未满，无法开始");
            return;
        }

        if self.seats.iter().any(|s| !s.connected) {
            self.send_error(conn_id, "players_disconnected", "仍有玩家掉线，无法开始");
            return;
        }

        if self.seats.iter().any(|s| {
            !s.ready && s.user_id.as_deref() != Some(self.host_user_id.as_str())
        }) {
            self.send_error(conn_id, "not_all_ready", "仍有玩家未准备");
            return;
        }

        let engine = GameEngine::new(self.game_type);
        let phase = engine.phase();
        let active_seats = engine.active_timer_seats();
        let initial_replay_view = engine.replay_view_json();

        self.match_roster_json = Some(self.capture_players_json());
        self.match_roster_names = self
            .seats
            .iter()
            .map(|s| {
                s.username
                    .clone()
                    .unwrap_or_else(|| format!("席位{}", s.seat + 1))
            })
            .collect();
        self.match_started_at = Some(Instant::now());
        self.last_match_id = None;
        self.replay_steps = vec![ReplayStep {
            step: 0,
            elapsed_ms: 0,
            actor_seat: None,
            actor_name: None,
            kind: "match_start".to_string(),
            action: None,
            summary: format!("{} 开局", self.game_type.display_name()),
            events: Vec::new(),
            view: initial_replay_view,
        }];
        self.game = Some(engine);
        self.outcome = None;
        self.pause = None;
        self.disconnect_deadlines.clear();
        self.forfeited_seats.clear();
        self.status = RoomStatus::Playing;
        self.clock.start_for_game(phase, &active_seats);

        self.broadcast_snapshot();
    }

    pub fn handle_rematch(&mut self, conn_id: u64) {
        let Some(seat) = self.require_seated_player(conn_id) else {
            return;
        };

        if self.status != RoomStatus::Finished {
            self.send_error(conn_id, "invalid_state", "只有已结束的房间才能再来一局");
            return;
        }

        if self.seats[seat].user_id.as_deref() != Some(self.host_user_id.as_str()) {
            self.send_error(conn_id, "not_host", "只有房主可以发起再来一局");
            return;
        }

        self.reset_to_waiting();
        self.broadcast_snapshot();
    }

    pub fn handle_action(&mut self, conn_id: u64, payload: Value) -> Option<PersistedMatch> {
        let seat = self.require_seated_player(conn_id)?;

        if self.status == RoomStatus::Paused {
            self.send_error(conn_id, "room_paused", "对局暂停中，等待掉线玩家重连");
            return None;
        }

        if self.status != RoomStatus::Playing {
            self.send_error(conn_id, "invalid_state", "当前未在对局中");
            return None;
        }

        // Flush clock before applying the move so an expired player cannot beat the 500ms ticker
        // or earn Fischer increment on an overdue turn.
        let (pre_phase, pre_active) = {
            let Some(engine) = self.game.as_ref() else {
                self.send_error(conn_id, "invalid_state", "对局尚未初始化");
                return None;
            };
            (engine.phase(), engine.active_timer_seats())
        };
        let timed_out = self.clock.tick(pre_phase, &pre_active);
        let mut timeout_record = None;
        let mut actor_timed_out = false;
        for expired_seat in timed_out {
            if expired_seat == seat {
                actor_timed_out = true;
            }
            if self.status != RoomStatus::Playing {
                break;
            }
            if let Some(rec) = self.apply_turn_timeout(expired_seat) {
                timeout_record = Some(rec);
            }
        }
        if timeout_record.is_some() || self.status != RoomStatus::Playing {
            self.send_error(conn_id, "turn_timed_out", "操作已超时，本局已结束");
            return timeout_record;
        }
        if actor_timed_out {
            self.send_error(conn_id, "turn_timed_out", "当前回合已超时");
            return None;
        }

        let action_copy = payload.clone();
        let Some(engine) = self.game.as_mut() else {
            self.send_error(conn_id, "invalid_state", "对局尚未初始化");
            return None;
        };

        let events = match engine.apply_json(seat, payload) {
            Ok(events) => events,
            Err(err) => {
                self.send_error(conn_id, "illegal_action", &err.to_string());
                return None;
            }
        };

        let phase = engine.phase();
        let active_seats = engine.active_timer_seats();
        let outcome = engine.outcome();
        let replay_view = engine.replay_view_json();
        self.record_replay_step(
            Some(seat),
            "action",
            Some(action_copy),
            &events,
            replay_view,
        );

        // Draw negotiation events do not advance turns and must never reset turn clocks or grant increment.
        let is_draw_negotiation_only = !events.is_empty()
            && events.iter().all(|e| {
                matches!(
                    e.kind.as_str(),
                    "draw_offered" | "draw_declined" | "draw_accepted"
                )
            })
            && phase != Phase::Finished
            && outcome.is_none();

        if !is_draw_negotiation_only {
            let reset_actor_setup = phase == Phase::Setup
                && events.iter().any(|e| {
                    matches!(
                        e.kind.as_str(),
                        "bidding_finished"
                            | "doubling_started"
                            | "redoubling_started"
                            | "bidding_redeal"
                            | "landlord_decided"
                            | "doubled"
                    )
                });
            self.clock
                .on_move_applied(seat, phase, &active_seats, reset_actor_setup);
        }

        if phase == Phase::Finished || outcome.is_some() {
            let final_outcome = outcome.unwrap_or(GameOutcome {
                winners: Vec::new(),
                is_draw: true,
                voided: false,
                reason: "finished".to_string(),
                scores: None,
            });
            return self.finalize_outcome(final_outcome, events);
        }

        self.broadcast_event(events);
        None
    }

    /// Handles an explicit `leave` message from a player or spectator.
    /// Returns `(should_close_conn, optional_persisted_match)`.
    pub fn handle_leave(&mut self, conn_id: u64) -> (bool, Option<PersistedMatch>) {
        let Some(conn) = self.connections.get(&conn_id) else {
            return (true, None);
        };
        let user_id = conn.user_id.clone();

        let Some(seat) = self.seat_of_user(&user_id) else {
            self.spectators.retain(|s| s.user_id != user_id);
            self.connections.remove(&conn_id);
            if self.connections.is_empty() {
                self.all_disconnected_since = Some(Instant::now());
            }
            self.broadcast_snapshot();
            return (true, None);
        };

        let players_before = self.capture_players_json();

        if matches!(self.status, RoomStatus::Playing | RoomStatus::Paused) {
            self.vacate_seat(seat);
            self.connections.retain(|_, c| c.user_id != user_id);
            if self.connections.is_empty() {
                self.all_disconnected_since = Some(Instant::now());
            }
            let record = self.apply_disconnect_timeout_for_seat(seat, Some(players_before));
            return (true, record);
        }

        self.vacate_seat(seat);
        self.connections.retain(|_, c| c.user_id != user_id);
        if self.connections.is_empty() {
            self.all_disconnected_since = Some(Instant::now());
        }
        self.broadcast_snapshot();
        (true, None)
    }

    /// Called periodically by the room ticker (every 500ms).
    /// Returns any newly persisted `PersistedMatch`es and whether the room should be destroyed.
    pub fn on_tick(&mut self) -> (Vec<PersistedMatch>, bool) {
        if self.should_destroy() {
            return (Vec::new(), true);
        }

        let mut records = Vec::new();

        match self.status {
            RoomStatus::Paused => {
                let now = Instant::now();
                let expired_seats: Vec<Seat> = self
                    .disconnect_deadlines
                    .iter()
                    .filter_map(|(&seat, &deadline)| (now >= deadline).then_some(seat))
                    .collect();

                if !expired_seats.is_empty() {
                    for seat in expired_seats {
                        if !matches!(self.status, RoomStatus::Playing | RoomStatus::Paused) {
                            break;
                        }
                        if let Some(rec) = self.apply_disconnect_timeout_for_seat(seat, None) {
                            records.push(rec);
                        }
                    }
                } else {
                    // Refresh remaining_ms in PauseInfo and push countdown update when whole seconds change.
                    let prev_sec = self.pause.as_ref().map(|p| p.remaining_ms / 1000);
                    self.pause = self.compute_pause_info();
                    let next_sec = self.pause.as_ref().map(|p| p.remaining_ms / 1000);
                    if prev_sec != next_sec {
                        self.broadcast_snapshot();
                    }
                }
            }
            RoomStatus::Playing => {
                let Some(engine) = self.game.as_ref() else {
                    return (records, false);
                };
                let phase = engine.phase();
                let active_seats = engine.active_timer_seats();
                let timed_out = self.clock.tick(phase, &active_seats);

                for seat in timed_out {
                    if self.status != RoomStatus::Playing {
                        break;
                    }
                    if let Some(rec) = self.apply_turn_timeout(seat) {
                        records.push(rec);
                    }
                }
            }
            RoomStatus::Waiting | RoomStatus::Finished => {}
        }

        (records, false)
    }

    fn apply_turn_timeout(&mut self, seat: Seat) -> Option<PersistedMatch> {
        let engine = self.game.as_mut()?;
        let events = match engine.on_timeout(seat) {
            Ok(events) => events,
            Err(err) => {
                tracing::debug!(room_id = %self.id, seat, error = %err, "ignored game timeout");
                return None;
            }
        };

        let phase = engine.phase();
        let active_seats = engine.active_timer_seats();
        let outcome = engine.outcome();
        let replay_view = engine.replay_view_json();
        self.record_replay_step(Some(seat), "timeout", None, &events, replay_view);
        self.clock.on_timeout_applied(phase, &active_seats);

        if phase == Phase::Finished || outcome.is_some() {
            let final_outcome = outcome.unwrap_or(GameOutcome {
                winners: Vec::new(),
                is_draw: true,
                voided: false,
                reason: "timeout".to_string(),
                scores: None,
            });
            return self.finalize_outcome(final_outcome, events);
        }

        self.broadcast_event(events);
        None
    }

    fn apply_disconnect_timeout_for_seat(
        &mut self,
        seat: Seat,
        players_override: Option<String>,
    ) -> Option<PersistedMatch> {
        self.disconnect_deadlines.remove(&seat);
        self.forfeited_seats.insert(seat);

        let players_json = players_override.unwrap_or_else(|| self.capture_players_json());
        let engine = self.game.as_mut()?;

        let events = match engine.on_disconnect_timeout(seat) {
            Ok(events) => events,
            Err(err) => {
                tracing::warn!(
                    room_id = %self.id,
                    seat,
                    error = %err,
                    "on_disconnect_timeout returned error"
                );
                Vec::new()
            }
        };

        let phase = engine.phase();
        let active_seats = engine.active_timer_seats();
        let outcome = engine.outcome();
        let replay_view = engine.replay_view_json();
        self.record_replay_step(
            Some(seat),
            "disconnect_timeout",
            None,
            &events,
            replay_view,
        );

        if let Some(final_outcome) = outcome {
            if final_outcome.voided {
                let mut notice_events = events;
                if !notice_events.iter().any(|e| e.kind == "match_voided") {
                    notice_events.push(GameEvent {
                        kind: "match_voided".to_string(),
                        payload: json!({
                            "seat": seat,
                            "reason": final_outcome.reason,
                        }),
                    });
                }
                self.reset_to_waiting();
                self.broadcast_event(notice_events);
                return None;
            }

            return self.finalize_outcome_with_players(final_outcome, events, players_json);
        }

        if phase == Phase::Finished {
            let fallback = GameOutcome {
                winners: Vec::new(),
                is_draw: true,
                voided: false,
                reason: "disconnect_timeout".to_string(),
                scores: None,
            };
            return self.finalize_outcome_with_players(fallback, events, players_json);
        }

        // Game continues (e.g. Junqi ally still alive).
        self.clock.on_seat_eliminated(seat, phase, &active_seats);
        self.pause = self.compute_pause_info();
        if self.pause.is_none() {
            self.status = RoomStatus::Playing;
            self.clock.set_paused(false);
        }
        self.broadcast_event(events);
        None
    }

    fn finalize_outcome(
        &mut self,
        outcome: GameOutcome,
        events: Vec<GameEvent>,
    ) -> Option<PersistedMatch> {
        if outcome.voided {
            let mut notice_events = events;
            if !notice_events.iter().any(|e| e.kind == "match_voided") {
                notice_events.push(GameEvent {
                    kind: "match_voided".to_string(),
                    payload: json!({ "reason": outcome.reason }),
                });
            }
            self.reset_to_waiting();
            self.broadcast_event(notice_events);
            return None;
        }

        let players_json = self
            .match_roster_json
            .clone()
            .unwrap_or_else(|| self.capture_players_json());
        self.finalize_outcome_with_players(outcome, events, players_json)
    }

    fn finalize_outcome_with_players(
        &mut self,
        outcome: GameOutcome,
        events: Vec<GameEvent>,
        players_json: String,
    ) -> Option<PersistedMatch> {
        let roster_json = self.match_roster_json.take().unwrap_or(players_json);
        let outcome_json = serde_json::to_string(&outcome).unwrap_or_else(|_| "{}".to_string());
        let step_count = self.replay_steps.len();
        let steps_json =
            serde_json::to_string(&self.replay_steps).unwrap_or_else(|_| "[]".to_string());
        let match_id = Uuid::new_v4().to_string();
        let record = MatchRecord {
            id: match_id.clone(),
            room_code: self.code.clone(),
            game_type: self.game_type.as_str().to_string(),
            players_json: roster_json,
            outcome_json,
            steps_json,
            finished_at: Utc::now(),
        };

        self.status = RoomStatus::Finished;
        self.outcome = Some(outcome);
        self.last_match_id = Some(match_id);
        self.pause = None;
        self.disconnect_deadlines.clear();
        self.clock.set_paused(true);
        if self.connections.is_empty() {
            self.all_disconnected_since = Some(Instant::now());
        }

        self.broadcast_event(events);
        Some(PersistedMatch {
            record,
            allow_spectators: self.allow_spectators,
            step_count,
        })
    }

    fn reset_to_waiting(&mut self) {
        let forfeited: Vec<Seat> = self.forfeited_seats.iter().copied().collect();
        for seat in forfeited {
            if seat < self.seats.len() && self.seats[seat].user_id.is_some() {
                self.vacate_seat(seat);
            }
        }
        self.status = RoomStatus::Waiting;
        self.game = None;
        self.outcome = None;
        self.last_match_id = None;
        self.pause = None;
        self.match_roster_json = None;
        self.match_roster_names.clear();
        self.match_started_at = None;
        self.replay_steps.clear();
        self.disconnect_deadlines.clear();
        self.forfeited_seats.clear();
        self.clock.reset();
        for seat in &mut self.seats {
            seat.ready = false;
        }
        if self.connections.is_empty() {
            self.all_disconnected_since = Some(Instant::now());
        }
    }

    fn record_replay_step(
        &mut self,
        actor_seat: Option<Seat>,
        kind: &str,
        action: Option<Value>,
        events: &[GameEvent],
        view: Value,
    ) {
        if self.replay_steps.len() >= MAX_REPLAY_STEPS {
            return;
        }
        let step = self.replay_steps.len() as u32;
        let elapsed_ms = self
            .match_started_at
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0);
        let actor_name = actor_seat.map(|s| {
            self.match_roster_names
                .get(s)
                .cloned()
                .or_else(|| self.seats.get(s).and_then(|info| info.username.clone()))
                .unwrap_or_else(|| format!("席位{}", s + 1))
        });
        let summary = summarize_replay_step(
            self.game_type,
            actor_name.as_deref(),
            kind,
            action.as_ref(),
            events,
        );
        self.replay_steps.push(ReplayStep {
            step,
            elapsed_ms,
            actor_seat,
            actor_name,
            kind: kind.to_string(),
            action,
            summary,
            events: events.to_vec(),
            view,
        });
    }

    fn vacate_seat(&mut self, seat: Seat) {
        let departing_user = self.seats[seat].user_id.take();
        self.seats[seat].username = None;
        self.seats[seat].ready = false;
        self.seats[seat].connected = false;
        self.disconnect_deadlines.remove(&seat);

        if departing_user.as_deref() == Some(self.host_user_id.as_str())
            && let Some(next_host) = self.seats.iter().find(|s| s.user_id.is_some())
        {
            self.host_user_id = next_host.user_id.clone().unwrap_or_default();
            self.host_username = next_host.username.clone().unwrap_or_default();
        }

        if self.is_empty() {
            self.empty_since = Some(Instant::now());
        }
    }

    fn require_seated_player(&self, conn_id: u64) -> Option<Seat> {
        let conn = self.connections.get(&conn_id)?;
        match conn.viewer {
            Viewer::Player { seat } => {
                if self.seats.get(seat).and_then(|s| s.user_id.as_deref())
                    == Some(conn.user_id.as_str())
                {
                    Some(seat)
                } else {
                    self.send_error(conn_id, "not_seated", "当前未坐在该座位");
                    None
                }
            }
            Viewer::Spectator => {
                self.send_error(conn_id, "spectator_readonly", "观战模式不可执行此操作");
                None
            }
        }
    }

    fn has_active_conn(&self, user_id: &str) -> bool {
        self.connections.values().any(|c| c.user_id == user_id)
    }

    fn compute_pause_info(&self) -> Option<PauseInfo> {
        let (&seat, &deadline) = self
            .disconnect_deadlines
            .iter()
            .min_by_key(|(_, deadline)| **deadline)?;
        let remaining_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u64;
        let username = self
            .seats
            .get(seat)
            .and_then(|s| s.username.clone())
            .unwrap_or_else(|| format!("座位{}", seat + 1));

        Some(PauseInfo {
            disconnected_seat: seat,
            username,
            remaining_ms,
        })
    }

    fn capture_players_json(&self) -> String {
        let players: Vec<Value> = self
            .seats
            .iter()
            .map(|s| {
                json!({
                    "seat": s.seat,
                    "user_id": s.user_id,
                    "username": s.username,
                })
            })
            .collect();
        serde_json::to_string(&players).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn build_snapshot(&self, viewer: Viewer) -> RoomSnapshot {
        let game_view = self.game.as_ref().map(|engine| engine.view_json(viewer));
        RoomSnapshot {
            id: self.id.clone(),
            code: self.code.clone(),
            name: self.name.clone(),
            game_type: self.game_type,
            status: self.status,
            host_user_id: self.host_user_id.clone(),
            allow_spectators: self.allow_spectators,
            reconnect_grace_secs: self.pause_grace.as_secs(),
            viewer,
            seats: self.seats.clone(),
            spectators: self.spectators.clone(),
            pause: self.pause.clone(),
            clock: self.clock.snapshot(),
            game: game_view,
            outcome: self.outcome.clone(),
            last_match_id: self.last_match_id.clone(),
            seq: self.seq,
        }
    }

    pub fn send_error(&self, conn_id: u64, code: &str, message: &str) {
        if let Some(conn) = self.connections.get(&conn_id) {
            let _ = conn.tx.try_send(ServerMessage::Error {
                payload: ErrorPayload {
                    code: code.to_string(),
                    message: message.to_string(),
                },
            });
        }
    }

    pub fn broadcast_snapshot(&mut self) {
        self.seq += 1;
        let seq = self.seq;
        let mut cache: HashMap<Viewer, RoomSnapshot> = HashMap::new();

        for conn in self.connections.values() {
            let snapshot = cache
                .entry(conn.viewer)
                .or_insert_with(|| self.build_snapshot(conn.viewer))
                .clone();
            let _ = conn.tx.try_send(ServerMessage::Snapshot {
                seq,
                payload: snapshot,
            });
        }
    }

    pub fn broadcast_event(&mut self, events: Vec<GameEvent>) {
        self.seq += 1;
        let seq = self.seq;
        let mut cache: HashMap<Viewer, RoomSnapshot> = HashMap::new();

        for conn in self.connections.values() {
            let snapshot = cache
                .entry(conn.viewer)
                .or_insert_with(|| self.build_snapshot(conn.viewer))
                .clone();
            let _ = conn.tx.try_send(ServerMessage::Event {
                seq,
                payload: RoomEventPayload {
                    events: events.clone(),
                    snapshot,
                },
            });
        }
    }
}

fn summarize_replay_step(
    game_type: GameType,
    actor: Option<&str>,
    kind: &str,
    action: Option<&Value>,
    events: &[GameEvent],
) -> String {
    let who = actor.unwrap_or("系统");
    if kind == "timeout" {
        return format!("{who} 超时处理");
    }
    if kind == "disconnect_timeout" {
        return format!("{who} 离席/掉线判处");
    }
    let act = action.and_then(|v| v.get("action")).and_then(Value::as_str);
    match (game_type, act) {
        (GameType::Gomoku, Some("place")) => {
            let r = action.and_then(|v| v["row"].as_u64()).unwrap_or(0) + 1;
            let c = action.and_then(|v| v["col"].as_u64()).unwrap_or(0) + 1;
            format!("{who} 落子 ({r}, {c})")
        }
        (GameType::Xiangqi | GameType::Chess, Some("move")) => {
            let fr = action.and_then(|v| v["from"][0].as_u64()).unwrap_or(0);
            let fc = action.and_then(|v| v["from"][1].as_u64()).unwrap_or(0);
            let tr = action.and_then(|v| v["to"][0].as_u64()).unwrap_or(0);
            let tc = action.and_then(|v| v["to"][1].as_u64()).unwrap_or(0);
            format!("{who} 行棋 ({fr},{fc})→({tr},{tc})")
        }
        (GameType::Doudizhu3 | GameType::Doudizhu4, Some("bid")) => {
            let score = action.and_then(|v| v["score"].as_u64()).unwrap_or(0);
            if score == 0 {
                format!("{who} 不叫")
            } else {
                format!("{who} 叫 {score} 分")
            }
        }
        (GameType::Doudizhu3 | GameType::Doudizhu4, Some("double")) => {
            let dbl = action.and_then(|v| v["double"].as_bool()).unwrap_or(false);
            if dbl {
                format!("{who} 加倍")
            } else {
                format!("{who} 不加倍")
            }
        }
        (GameType::Doudizhu3 | GameType::Doudizhu4, Some("play")) => {
            let n = action
                .and_then(|v| v["card_ids"].as_array())
                .map_or(0, Vec::len);
            format!("{who} 出牌 {n} 张")
        }
        (GameType::Junqi | GameType::Junqi2, Some("swap_setup")) => format!("{who} 调整布阵"),
        (GameType::Junqi | GameType::Junqi2, Some("load_preset")) => format!("{who} 载入预设阵型"),
        (GameType::Junqi | GameType::Junqi2, Some("confirm_setup")) => format!("{who} 锁定布阵"),
        (GameType::Junqi | GameType::Junqi2, Some("move")) => {
            let from = action.and_then(|v| v["from"].as_u64()).unwrap_or(0);
            let to = action.and_then(|v| v["to"].as_u64()).unwrap_or(0);
            let battle = events.iter().any(|e| e.kind == "battle");
            if battle {
                format!("{who} 进击 #{from}→#{to}（交锋）")
            } else {
                format!("{who} 行军 #{from}→#{to}")
            }
        }
        (_, Some("pass")) => format!("{who} 过牌/虚手"),
        (_, Some("skip")) => format!("{who} 跳过本轮"),
        (_, Some("resign") | Some("surrender")) => format!("{who} 认输/投降"),
        (_, Some("offer_draw")) => format!("{who} 提议和棋"),
        (_, Some("respond_draw")) => {
            let acc = action.and_then(|v| v["accept"].as_bool()).unwrap_or(false);
            if acc {
                format!("{who} 同意和棋")
            } else {
                format!("{who} 拒绝和棋")
            }
        }
        _ => format!("{who} 执行操作"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_turn_action_triggers_timeout_instead_of_fischer_increment() {
        let host = UserPublic {
            id: "u0".to_string(),
            username: "Alice".to_string(),
        };
        let guest = UserPublic {
            id: "u1".to_string(),
            username: "Bob".to_string(),
        };
        let timer = TimerConfig {
            per_move_secs: Some(30),
            total_secs: Some(60),
            increment_secs: Some(10),
            setup_secs: None,
        };
        let mut room = Room::new(
            RoomConfig {
                id: "r1".to_string(),
                code: "ABCD".to_string(),
                name: "Clock Flush Test".to_string(),
                game_type: GameType::Gomoku,
                timer,
                allow_spectators: true,
                pause_grace: Duration::from_secs(180),
                empty_ttl: Duration::from_secs(120),
            },
            host.clone(),
        );
        let (tx0, _rx0) = mpsc::channel(32);
        let (tx1, _rx1) = mpsc::channel(32);
        room.join_seat(&guest).unwrap();
        let (c0, _) = room.register_connection(&host, false, tx0).unwrap();
        let (c1, _) = room.register_connection(&guest, false, tx1).unwrap();
        room.handle_ready(c1, true);
        room.handle_start(c0);
        assert_eq!(room.status, RoomStatus::Playing);

        // Expire seat 0's turn clock right before seat 0 sends an overdue move.
        room.clock.force_turn_zero_for_test(0);
        let persisted = room
            .handle_action(c0, json!({ "action": "place", "row": 7, "col": 7 }))
            .expect("overdue move must finish game via timeout");
        assert_eq!(room.status, RoomStatus::Finished);
        let outcome = room.outcome.as_ref().expect("outcome");
        assert_eq!(outcome.winners, vec![1]);
        assert_eq!(outcome.reason, "timeout");
        assert_eq!(persisted.record.room_code, "ABCD");
    }
}
