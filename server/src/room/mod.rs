pub mod clock;
pub mod instance;
pub mod ws;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{FromRef, Path as AxumPath, Query, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_extra::extract::cookie::Key;
use dashmap::DashMap;
use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;
use uuid::Uuid;

use crate::auth::{self, AuthSession, AuthState, AuthUser};
use crate::db::{Database, Storage};
use crate::games::{GameOutcome, GameType};
use crate::protocol::{
    CreateRoomRequest, MatchPlayerEntry, MatchReplayDetail, MatchSummaryItem, ReplayStep,
    RoomStatus, RoomSummary, UserPublic,
};

use self::instance::{Room, RoomConfig};
use self::ws::persist_match_record;

pub type RoomHandle = Arc<Mutex<Room>>;

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub const DEFAULT_PAUSE_GRACE: Duration = Duration::from_secs(180);
pub const DEFAULT_EMPTY_ROOM_TTL: Duration = Duration::from_secs(120);
pub const MIN_RECONNECT_GRACE_SECS: u64 = 10;
pub const MAX_RECONNECT_GRACE_SECS: u64 = 1800;
pub const MAX_ACTIVE_ROOMS: usize = 256;
pub const MAX_ROOMS_PER_HOST: usize = 5;
const MAX_WS_MESSAGE_BYTES: usize = 64 * 1024;
const TICK_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub struct RoomManager {
    rooms: Arc<DashMap<String, RoomHandle>>,
    rooms_by_code: Arc<DashMap<String, RoomHandle>>,
    create_lock: Arc<Mutex<()>>,
    db: Database,
    pause_grace: Duration,
    empty_ttl: Duration,
}

impl RoomManager {
    pub fn new(db: Database) -> Self {
        Self::with_timeouts(db, DEFAULT_PAUSE_GRACE, DEFAULT_EMPTY_ROOM_TTL)
    }

    pub fn with_timeouts(db: Database, pause_grace: Duration, empty_ttl: Duration) -> Self {
        Self {
            rooms: Arc::new(DashMap::new()),
            rooms_by_code: Arc::new(DashMap::new()),
            create_lock: Arc::new(Mutex::new(())),
            db,
            pause_grace,
            empty_ttl,
        }
    }

    pub async fn list_rooms_for(&self, viewer_user_id: &str) -> Vec<RoomSummary> {
        let handles: Vec<RoomHandle> = self.rooms.iter().map(|e| Arc::clone(e.value())).collect();
        let mut summaries = Vec::with_capacity(handles.len());
        for handle in handles {
            let guard = handle.lock().await;
            if guard.allow_spectators
                || guard.status == RoomStatus::Waiting
                || guard.is_participant(viewer_user_id)
            {
                summaries.push(guard.summary());
            }
        }
        summaries.sort_by(|a, b| a.code.cmp(&b.code));
        summaries
    }

    pub async fn create_room(
        &self,
        host: UserPublic,
        req: CreateRoomRequest,
    ) -> Result<RoomSummary, (&'static str, &'static str)> {
        let _create_guard = self.create_lock.lock().await;

        if self.rooms.len() >= MAX_ACTIVE_ROOMS {
            return Err(("too_many_rooms", "当前服务器房间数已达上限，请稍后再试"));
        }

        let handles: Vec<RoomHandle> = self.rooms.iter().map(|e| Arc::clone(e.value())).collect();
        let mut hosted_count = 0usize;
        for handle in handles {
            let guard = handle.lock().await;
            if guard.host_user_id == host.id {
                hosted_count += 1;
            }
        }
        if hosted_count >= MAX_ROOMS_PER_HOST {
            return Err(("too_many_rooms", "同一用户最多同时持有 5 个房间"));
        }

        let id = Uuid::new_v4().to_string();
        let code = self.generate_unique_code();
        let sanitized_name: String = req
            .name
            .as_deref()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let trimmed_name = sanitized_name.trim();
        let name = if trimmed_name.is_empty() {
            format!("{} #{}", req.game_type.display_name(), code)
        } else {
            trimmed_name.chars().take(32).collect::<String>()
        };
        let timer = req.timer.unwrap_or_else(|| req.game_type.default_timer());
        let pause_grace = req
            .reconnect_grace_secs
            .map(Duration::from_secs)
            .unwrap_or(self.pause_grace);

        let room = Room::new(
            RoomConfig {
                id: id.clone(),
                code: code.clone(),
                name,
                game_type: req.game_type,
                timer,
                allow_spectators: req.allow_spectators,
                pause_grace,
                empty_ttl: self.empty_ttl,
            },
            host,
        );
        let summary = room.summary();
        let handle = Arc::new(Mutex::new(room));

        self.rooms.insert(id.clone(), Arc::clone(&handle));
        self.rooms_by_code.insert(code.clone(), Arc::clone(&handle));
        self.spawn_ticker(id, code, handle);

        Ok(summary)
    }

    pub async fn find_room(&self, id_or_code: &str) -> Option<RoomHandle> {
        let trimmed = id_or_code.trim();
        if let Some(entry) = self.rooms.get(trimmed) {
            return Some(Arc::clone(entry.value()));
        }

        let needle = trimmed.to_uppercase();
        self.rooms_by_code
            .get(&needle)
            .map(|entry| Arc::clone(entry.value()))
    }

    fn generate_unique_code(&self) -> String {
        for _ in 0..32 {
            let code = random_room_code(4);
            if !self.rooms_by_code.contains_key(&code) {
                return code;
            }
        }
        loop {
            let code = random_room_code(6);
            if !self.rooms_by_code.contains_key(&code) {
                return code;
            }
        }
    }

    fn spawn_ticker(&self, room_id: String, room_code: String, handle: RoomHandle) {
        let rooms = Arc::clone(&self.rooms);
        let rooms_by_code = Arc::clone(&self.rooms_by_code);
        let db = self.db.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(TICK_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                if !rooms.contains_key(&room_id) {
                    break;
                }

                let (records, destroy) = {
                    let mut guard = handle.lock().await;
                    guard.on_tick()
                };

                for rec in records {
                    persist_match_record(&db, &rec).await;
                }

                if destroy {
                    rooms.remove(&room_id);
                    rooms_by_code.remove(&room_code);
                    tracing::info!(room_id = %room_id, room_code = %room_code, "auto-destroyed empty room");
                    break;
                }
            }
        });
    }
}

fn random_room_code(len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| {
            let idx = rng.gen_range(0..CODE_ALPHABET.len());
            CODE_ALPHABET[idx] as char
        })
        .collect()
}

#[derive(Clone)]
pub struct AppState {
    pub db: Database,
    pub auth: AuthState,
    pub rooms: RoomManager,
}

impl AppState {
    pub fn new(db: Database, cookie_key: Key) -> Self {
        let auth = AuthState::new(db.clone(), cookie_key);
        let rooms = RoomManager::new(db.clone());
        Self { db, auth, rooms }
    }

    pub fn with_room_timeouts(
        db: Database,
        cookie_key: Key,
        pause_grace: Duration,
        empty_ttl: Duration,
    ) -> Self {
        Self::with_options(db, cookie_key, pause_grace, empty_ttl, false, false)
    }

    pub fn with_options(
        db: Database,
        cookie_key: Key,
        pause_grace: Duration,
        empty_ttl: Duration,
        cookie_secure: bool,
        trust_proxy: bool,
    ) -> Self {
        let auth = AuthState::with_options(db.clone(), cookie_key, cookie_secure, trust_proxy);
        let rooms = RoomManager::with_timeouts(db.clone(), pause_grace, empty_ttl);
        Self { db, auth, rooms }
    }
}

impl FromRef<AppState> for AuthState {
    fn from_ref(state: &AppState) -> Self {
        state.auth.clone()
    }
}

impl FromRef<AppState> for Key {
    fn from_ref(state: &AppState) -> Self {
        state.auth.cookie_key.clone()
    }
}

impl FromRef<AppState> for RoomManager {
    fn from_ref(state: &AppState) -> Self {
        state.rooms.clone()
    }
}

/// Builds the full HTTP + WebSocket Axum router including `/healthz`, auth, rooms, WS, and
/// static file serving from `web_dist_dir` (with `index.html` fallback).
pub fn build_app(state: AppState, web_dist_dir: &Path) -> Router {
    let index_file = web_dist_dir.join("index.html");
    let static_service = ServeDir::new(web_dist_dir).fallback(ServeFile::new(index_file));

    build_api_app(state)
        .fallback_service(static_service)
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
}

/// Builds the API + WebSocket router without static file serving (convenient for backend tests).
pub fn build_api_app(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .merge(auth::auth_router::<AppState>())
        .route("/api/rooms", get(list_rooms).post(create_room))
        .route("/api/rooms/{id}/join", post(join_room))
        .route("/api/rooms/{id}/spectate", post(spectate_room))
        .route("/api/matches", get(list_matches))
        .route("/api/matches/{id}", get(get_match_replay))
        .route("/ws/rooms/{id}", get(ws_room))
        .with_state(state)
}

async fn healthz(State(state): State<AppState>) -> Response {
    let backend = state.db.backend_name();
    match state.db.health_check().await {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "db": backend })),
        )
            .into_response(),
        Err(err) => {
            tracing::error!(error = %err, db = backend, "health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "ok": false, "db": backend })),
            )
                .into_response()
        }
    }
}

#[derive(Serialize)]
struct RoomsResponse {
    rooms: Vec<RoomSummary>,
}

#[derive(Serialize)]
struct RoomResponse {
    room: RoomSummary,
}

#[derive(Serialize)]
struct JoinRoomResponse {
    room: RoomSummary,
    seat: usize,
}

#[derive(Deserialize)]
struct WsQuery {
    mode: Option<String>,
}

async fn list_rooms(
    State(rooms): State<RoomManager>,
    AuthUser(user): AuthUser,
) -> Json<RoomsResponse> {
    let list = rooms.list_rooms_for(&user.id).await;
    Json(RoomsResponse { rooms: list })
}

async fn create_room(
    State(rooms): State<RoomManager>,
    AuthUser(user): AuthUser,
    Json(req): Json<CreateRoomRequest>,
) -> Response {
    if let Some(ref timer) = req.timer
        && let Err((code, msg)) = validate_timer_config(timer)
    {
        return json_error(StatusCode::BAD_REQUEST, code, msg);
    }
    if let Some(grace) = req.reconnect_grace_secs
        && !(MIN_RECONNECT_GRACE_SECS..=MAX_RECONNECT_GRACE_SECS).contains(&grace)
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            "invalid_reconnect_grace",
            "断线回座时间需在 10 至 1800 秒之间",
        );
    }
    match rooms.create_room(user, req).await {
        Ok(room) => (StatusCode::OK, Json(RoomResponse { room })).into_response(),
        Err((code, msg)) => json_error(StatusCode::TOO_MANY_REQUESTS, code, msg),
    }
}

fn validate_timer_config(
    timer: &crate::games::TimerConfig,
) -> Result<(), (&'static str, &'static str)> {
    const MAX_TIMER_SECS: u32 = 86_400;
    if let Some(secs) = timer.per_move_secs
        && (secs == 0 || secs > MAX_TIMER_SECS)
    {
        return Err(("invalid_timer", "每步限时需在 1 至 86400 秒之间"));
    }
    if let Some(secs) = timer.total_secs
        && (secs == 0 || secs > MAX_TIMER_SECS)
    {
        return Err(("invalid_timer", "包干总时长需在 1 至 86400 秒之间"));
    }
    if let Some(secs) = timer.setup_secs
        && (secs == 0 || secs > MAX_TIMER_SECS)
    {
        return Err(("invalid_timer", "布阵限时需在 1 至 86400 秒之间"));
    }
    if let Some(secs) = timer.increment_secs
        && secs > MAX_TIMER_SECS
    {
        return Err(("invalid_timer", "每步加秒数值超出范围"));
    }
    Ok(())
}

async fn join_room(
    State(rooms): State<RoomManager>,
    AuthUser(user): AuthUser,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(handle) = rooms.find_room(&id).await else {
        return json_error(StatusCode::NOT_FOUND, "room_not_found", "房间不存在");
    };

    let mut guard = handle.lock().await;
    match guard.join_seat(&user) {
        Ok(seat) => (
            StatusCode::OK,
            Json(JoinRoomResponse {
                room: guard.summary(),
                seat,
            }),
        )
            .into_response(),
        Err((code, msg)) => json_error(StatusCode::CONFLICT, code, msg),
    }
}

async fn spectate_room(
    State(rooms): State<RoomManager>,
    AuthUser(user): AuthUser,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(handle) = rooms.find_room(&id).await else {
        return json_error(StatusCode::NOT_FOUND, "room_not_found", "房间不存在");
    };

    let mut guard = handle.lock().await;
    match guard.join_spectator(&user) {
        Ok(()) => (
            StatusCode::OK,
            Json(RoomResponse {
                room: guard.summary(),
            }),
        )
            .into_response(),
        Err((code, msg)) => json_error(StatusCode::CONFLICT, code, msg),
    }
}

fn is_origin_allowed(origin: &str, host: Option<&str>) -> bool {
    let Some(host_val) = host.map(str::trim).filter(|h| !h.is_empty()) else {
        return false;
    };
    let rest = origin
        .trim()
        .strip_prefix("https://")
        .or_else(|| origin.trim().strip_prefix("http://"));
    let Some(authority) = rest else {
        return false;
    };
    if authority.contains('/') || authority.contains('@') || authority.contains('?') {
        return false;
    }
    authority.eq_ignore_ascii_case(host_val)
}

async fn ws_room(
    State(state): State<AppState>,
    AuthSession { user, session_id }: AuthSession,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
        if !is_origin_allowed(origin, host) {
            return json_error(StatusCode::FORBIDDEN, "invalid_origin", "非法的 WebSocket 来源");
        }
    }

    let Some(handle) = state.rooms.find_room(&id).await else {
        return json_error(StatusCode::NOT_FOUND, "room_not_found", "房间不存在");
    };

    let prefer_spectate = query.mode.as_deref() == Some("spectate");
    let db = state.db.clone();
    let logout_rx = state.auth.logout_tx.subscribe();

    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .max_frame_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| {
            ws::handle_socket(socket, handle, db, user, session_id, logout_rx, prefer_spectate)
        })
}

fn json_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(serde_json::json!({
            "code": code,
            "error": message,
            "message": message,
        })),
    )
        .into_response()
}

fn parse_game_type_str(s: &str) -> GameType {
    match s {
        "gomoku" => GameType::Gomoku,
        "xiangqi" => GameType::Xiangqi,
        "chess" => GameType::Chess,
        "doudizhu3" => GameType::Doudizhu3,
        "doudizhu4" => GameType::Doudizhu4,
        "junqi" => GameType::Junqi,
        "junqi2" => GameType::Junqi2,
        _ => GameType::Gomoku,
    }
}

fn parse_players_and_outcome(
    players_json: &str,
    outcome_json: &str,
) -> (Vec<MatchPlayerEntry>, GameOutcome) {
    let players: Vec<MatchPlayerEntry> = serde_json::from_str(players_json).unwrap_or_default();
    let outcome: GameOutcome = serde_json::from_str(outcome_json).unwrap_or(GameOutcome {
        winners: Vec::new(),
        is_draw: false,
        voided: false,
        reason: "finished".to_string(),
        scores: None,
    });
    (players, outcome)
}

fn is_match_player(players: &[MatchPlayerEntry], user_id: &str) -> bool {
    players
        .iter()
        .any(|p| p.user_id.as_deref() == Some(user_id))
}

async fn list_matches(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Response {
    match state.db.list_match_summaries(50).await {
        Ok(records) => {
            let matches: Vec<MatchSummaryItem> = records
                .into_iter()
                .filter_map(|rec| {
                    let (players, outcome) =
                        parse_players_and_outcome(&rec.players_json, &rec.outcome_json);
                    if !rec.allow_spectators && !is_match_player(&players, &user.id) {
                        return None;
                    }
                    Some(MatchSummaryItem {
                        id: rec.id,
                        room_code: rec.room_code,
                        game_type: parse_game_type_str(&rec.game_type),
                        players,
                        outcome,
                        step_count: rec.step_count,
                        finished_at: rec.finished_at.to_rfc3339(),
                    })
                })
                .collect();
            (StatusCode::OK, Json(serde_json::json!({ "matches": matches }))).into_response()
        }
        Err(err) => {
            tracing::error!(error = %err, "failed to list match records");
            json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "db_error",
                "读取对局记录失败",
            )
        }
    }
}

async fn get_match_replay(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    AxumPath(id): AxumPath<String>,
) -> Response {
    match state.db.get_match_record_with_visibility(&id).await {
        Ok(Some((rec, allow_spectators))) => {
            let (players, outcome) =
                parse_players_and_outcome(&rec.players_json, &rec.outcome_json);
            if !allow_spectators && !is_match_player(&players, &user.id) {
                return json_error(
                    StatusCode::FORBIDDEN,
                    "spectators_disabled",
                    "该对局已关闭观战，仅参赛玩家可查看复盘",
                );
            }
            let steps: Vec<ReplayStep> =
                serde_json::from_str(&rec.steps_json).unwrap_or_default();
            let detail = MatchReplayDetail {
                id: rec.id,
                room_code: rec.room_code,
                game_type: parse_game_type_str(&rec.game_type),
                players,
                outcome,
                steps,
                finished_at: rec.finished_at.to_rfc3339(),
            };
            (StatusCode::OK, Json(serde_json::json!({ "match": detail }))).into_response()
        }
        Ok(None) => json_error(StatusCode::NOT_FOUND, "match_not_found", "未找到该对局记录"),
        Err(err) => {
            tracing::error!(error = %err, match_id = %id, "failed to load match replay");
            json_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "db_error",
                "读取对局重放失败",
            )
        }
    }
}
