use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use argon2::password_hash::rand_core::{OsRng as ArgonOsRng, RngCore};
use argon2::password_hash::SaltString;
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::extract::{ConnectInfo, FromRef, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_extra::extract::cookie::{Cookie, Key, SameSite, SignedCookieJar};
use chrono::{Duration as ChronoDuration, Utc};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::db::{Database, DbError, SessionRecord, Storage, User};
use crate::protocol::UserPublic;

pub const SESSION_COOKIE_NAME: &str = "game_session";
const SESSION_TTL_DAYS: i64 = 7;
const SECRET_KEY_LEN: usize = 64;
const DEFAULT_MAX_LOGIN_ATTEMPTS: usize = 12;
const DEFAULT_MAX_REGISTER_ATTEMPTS: usize = 20;
const DEFAULT_RATE_WINDOW: Duration = Duration::from_secs(60);
const MAX_LIMITER_BUCKETS: usize = 2048;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("{0}")]
    Validation(String),
    #[error("用户名已被注册")]
    UsernameTaken,
    #[error("用户名或密码错误")]
    InvalidCredentials,
    #[error("未登录或会话已过期")]
    Unauthorized,
    #[error("尝试过于频繁，请稍后再试")]
    RateLimited,
    #[error("password hashing error: {0}")]
    PasswordHash(String),
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let (status, code, message) = match &self {
            Self::Validation(msg) => (StatusCode::BAD_REQUEST, "validation_error", msg.clone()),
            Self::UsernameTaken => (StatusCode::CONFLICT, "username_taken", self.to_string()),
            Self::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                self.to_string(),
            ),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized", self.to_string()),
            Self::RateLimited => (
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                self.to_string(),
            ),
            Self::PasswordHash(_) | Self::Db(_) | Self::Io(_) => {
                tracing::error!(error = %self, "internal auth error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "服务器内部错误".to_string(),
                )
            }
        };

        let body = serde_json::json!({
            "code": code,
            "error": message,
            "message": message,
        });
        (status, Json(body)).into_response()
    }
}

#[derive(Debug)]
pub struct SlidingWindowLimiter {
    attempts: DashMap<String, VecDeque<Instant>>,
    max_attempts: usize,
    window: Duration,
}

impl SlidingWindowLimiter {
    pub fn new(max_attempts: usize, window: Duration) -> Self {
        Self {
            attempts: DashMap::new(),
            max_attempts,
            window,
        }
    }

    pub fn allows(&self, key: &str, now: Instant) -> bool {
        let should_remove = {
            let Some(mut entry) = self.attempts.get_mut(key) else {
                return true;
            };
            let queue = entry.value_mut();
            prune_queue(queue, now, self.window);
            if queue.is_empty() {
                true
            } else {
                return queue.len() < self.max_attempts;
            }
        };
        if should_remove {
            self.attempts.remove(key);
        }
        true
    }

    pub fn record(&self, key: &str, now: Instant) {
        if !self.attempts.contains_key(key) && self.attempts.len() >= MAX_LIMITER_BUCKETS {
            self.prune_expired(now);
            self.evict_oldest_if_full();
        }
        let mut entry = self.attempts.entry(key.to_string()).or_default();
        let queue = entry.value_mut();
        prune_queue(queue, now, self.window);
        queue.push_back(now);
    }

    pub fn check_and_record(&self, key: &str) -> bool {
        let now = Instant::now();
        if !self.attempts.contains_key(key) && self.attempts.len() >= MAX_LIMITER_BUCKETS {
            self.prune_expired(now);
            self.evict_oldest_if_full();
        }
        let mut entry = self.attempts.entry(key.to_string()).or_default();
        let queue = entry.value_mut();
        prune_queue(queue, now, self.window);
        if queue.len() >= self.max_attempts {
            return false;
        }
        queue.push_back(now);
        true
    }

    pub fn bucket_count(&self) -> usize {
        self.attempts.len()
    }

    fn prune_expired(&self, now: Instant) {
        self.attempts.retain(|_, queue| {
            prune_queue(queue, now, self.window);
            !queue.is_empty()
        });
    }

    fn evict_oldest_if_full(&self) {
        if self.attempts.len() < MAX_LIMITER_BUCKETS {
            return;
        }
        let mut candidates: Vec<(String, Instant)> = self
            .attempts
            .iter()
            .filter_map(|e| e.value().back().copied().map(|ts| (e.key().clone(), ts)))
            .collect();
        candidates.sort_by_key(|(_, ts)| *ts);
        let to_evict = (self.attempts.len() + 1).saturating_sub(MAX_LIMITER_BUCKETS) + 64;
        for (k, _) in candidates.into_iter().take(to_evict) {
            self.attempts.remove(&k);
        }
    }
}

fn prune_queue(queue: &mut VecDeque<Instant>, now: Instant, window: Duration) {
    while let Some(&front) = queue.front() {
        if now.duration_since(front) >= window {
            queue.pop_front();
        } else {
            break;
        }
    }
}

/// Login rate limiter keyed by client IP and `(IP, username)` pair so one attacker
/// cannot lock out a legitimate victim across different IPs.
#[derive(Debug)]
pub struct LoginRateLimiter {
    inner: SlidingWindowLimiter,
    guard: std::sync::Mutex<()>,
}

impl Default for LoginRateLimiter {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_LOGIN_ATTEMPTS, DEFAULT_RATE_WINDOW)
    }
}

impl LoginRateLimiter {
    pub fn new(max_attempts: usize, window: Duration) -> Self {
        Self {
            inner: SlidingWindowLimiter::new(max_attempts, window),
            guard: std::sync::Mutex::new(()),
        }
    }

    pub fn is_allowed(&self, ip: &str, username: &str) -> bool {
        let _lock = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let ip_key = format!("ip:{ip}");
        let pair_key = format!("pair:{ip}:{}", username.trim().to_lowercase());
        self.inner.allows(&ip_key, now) && self.inner.allows(&pair_key, now)
    }

    pub fn record_failure(&self, ip: &str, username: &str) {
        let _lock = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let ip_key = format!("ip:{ip}");
        let pair_key = format!("pair:{ip}:{}", username.trim().to_lowercase());
        self.inner.record(&ip_key, now);
        self.inner.record(&pair_key, now);
    }

    pub fn check_and_record(&self, ip: &str, username: &str) -> bool {
        let _lock = self.guard.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let ip_key = format!("ip:{ip}");
        let pair_key = format!("pair:{ip}:{}", username.trim().to_lowercase());
        if !(self.inner.allows(&ip_key, now) && self.inner.allows(&pair_key, now)) {
            return false;
        }
        self.inner.record(&ip_key, now);
        self.inner.record(&pair_key, now);
        true
    }
}

#[derive(Clone)]
pub struct AuthState {
    pub db: Database,
    pub cookie_key: Key,
    pub rate_limiter: Arc<LoginRateLimiter>,
    pub register_limiter: Arc<SlidingWindowLimiter>,
    pub cookie_secure: bool,
    pub trust_proxy: bool,
    pub logout_tx: broadcast::Sender<String>,
    dummy_hash: Arc<String>,
}

impl AuthState {
    pub fn new(db: Database, cookie_key: Key) -> Self {
        Self::with_options(db, cookie_key, false, false)
    }

    pub fn with_options(
        db: Database,
        cookie_key: Key,
        cookie_secure: bool,
        trust_proxy: bool,
    ) -> Self {
        let salt = SaltString::generate(&mut ArgonOsRng);
        let dummy_hash = build_argon2()
            .hash_password(b"__dummy_timing_pad__", &salt)
            .map(|h| h.to_string())
            .unwrap_or_default();
        let (logout_tx, _) = broadcast::channel(64);
        Self {
            db,
            cookie_key,
            rate_limiter: Arc::new(LoginRateLimiter::default()),
            register_limiter: Arc::new(SlidingWindowLimiter::new(
                DEFAULT_MAX_REGISTER_ATTEMPTS,
                DEFAULT_RATE_WINDOW,
            )),
            cookie_secure,
            trust_proxy,
            logout_tx,
            dummy_hash: Arc::new(dummy_hash),
        }
    }
}

impl FromRef<AuthState> for Key {
    fn from_ref(state: &AuthState) -> Self {
        state.cookie_key.clone()
    }
}

/// Loads the 64-byte cookie signing key from `<data_dir>/secret.key`, generating and persisting
/// a new random key (with 0600 permissions on Unix) if the file does not exist yet.
pub fn load_or_create_secret_key(data_dir: &Path) -> Result<Key, AuthError> {
    std::fs::create_dir_all(data_dir)?;
    let key_path = data_dir.join("secret.key");

    if key_path.exists() {
        let bytes = std::fs::read(&key_path)?;
        if bytes.len() >= SECRET_KEY_LEN {
            return Ok(Key::from(&bytes));
        }
        tracing::warn!(
            path = %key_path.display(),
            len = bytes.len(),
            "existing secret.key is shorter than 64 bytes; regenerating"
        );
    }

    let mut secret = [0u8; SECRET_KEY_LEN];
    ArgonOsRng.fill_bytes(&mut secret);

    let mut create_opts = std::fs::OpenOptions::new();
    create_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        create_opts.mode(0o600);
    }

    use std::io::Write;
    match create_opts.open(&key_path) {
        Ok(mut file) => {
            file.write_all(&secret)?;
            file.sync_all()?;
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            let bytes = std::fs::read(&key_path)?;
            if bytes.len() >= SECRET_KEY_LEN {
                return Ok(Key::from(&bytes));
            }
            let tmp_path = data_dir.join(format!("secret.key.tmp.{}", Uuid::new_v4()));
            let mut tmp_opts = std::fs::OpenOptions::new();
            tmp_opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                tmp_opts.mode(0o600);
            }
            let mut tmp_file = tmp_opts.open(&tmp_path)?;
            tmp_file.write_all(&secret)?;
            tmp_file.sync_all()?;
            std::fs::rename(&tmp_path, &key_path)?;
        }
        Err(err) => return Err(err.into()),
    }

    Ok(Key::from(&secret))
}

#[cfg(all(feature = "fast-test-hash", not(debug_assertions)))]
compile_error!("The `fast-test-hash` feature must never be enabled in release builds!");

fn build_argon2() -> Argon2<'static> {
    #[cfg(feature = "fast-test-hash")]
    {
        let params = argon2::Params::new(256, 1, 1, None).expect("valid fast test argon2 params");
        Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
    }
    #[cfg(not(feature = "fast-test-hash"))]
    {
        Argon2::default()
    }
}

pub async fn hash_password(password: String) -> Result<String, AuthError> {
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut ArgonOsRng);
        build_argon2()
            .hash_password(password.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|err| AuthError::PasswordHash(err.to_string()))
    })
    .await
    .map_err(|err| AuthError::PasswordHash(err.to_string()))?
}

pub async fn verify_password(password: String, password_hash: String) -> Result<bool, AuthError> {
    tokio::task::spawn_blocking(move || {
        let parsed = PasswordHash::new(&password_hash)
            .map_err(|err| AuthError::PasswordHash(err.to_string()))?;
        Ok(build_argon2()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    })
    .await
    .map_err(|err| AuthError::PasswordHash(err.to_string()))?
}

pub fn make_session_cookie(user_id: &str, session_id: &str, secure: bool) -> Cookie<'static> {
    let expires_at = Utc::now().timestamp() + SESSION_TTL_DAYS * 86_400;
    let value = format!("{user_id}|{session_id}|{expires_at}");
    Cookie::build((SESSION_COOKIE_NAME, value))
        .http_only(true)
        .same_site(SameSite::Lax)
        .path("/")
        .max_age(time::Duration::days(SESSION_TTL_DAYS))
        .secure(secure)
        .build()
}

pub fn make_logout_cookie(secure: bool) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE_NAME, ""))
        .http_only(true)
        .same_site(SameSite::Lax)
        .path("/")
        .max_age(time::Duration::ZERO)
        .secure(secure)
        .build()
}

pub fn extract_session_tokens(jar: &SignedCookieJar) -> Option<(String, String)> {
    let cookie = jar.get(SESSION_COOKIE_NAME)?;
    let mut parts = cookie.value().split('|');
    let user_id = parts.next()?;
    let session_id = parts.next()?;
    let exp_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let exp_ts: i64 = exp_str.parse().ok()?;
    if user_id.is_empty() || session_id.is_empty() || exp_ts <= Utc::now().timestamp() {
        return None;
    }
    Some((user_id.to_string(), session_id.to_string()))
}

pub async fn resolve_session(
    db: &Database,
    jar: &SignedCookieJar,
) -> Result<Option<(UserPublic, String)>, AuthError> {
    let Some((user_id, session_id)) = extract_session_tokens(jar) else {
        return Ok(None);
    };

    let Some(session) = db.find_session(&session_id).await? else {
        return Ok(None);
    };
    if session.user_id != user_id || session.expires_at <= Utc::now() {
        return Ok(None);
    }

    let user = db.find_user_by_id(&user_id).await?;
    Ok(user.map(|u| {
        (
            UserPublic {
                id: u.id,
                username: u.username,
            },
            session_id,
        )
    }))
}

pub async fn resolve_session_user(
    db: &Database,
    jar: &SignedCookieJar,
) -> Result<Option<UserPublic>, AuthError> {
    Ok(resolve_session(db, jar).await?.map(|(user, _)| user))
}

pub async fn require_session(
    db: &Database,
    jar: &SignedCookieJar,
) -> Result<(UserPublic, String), AuthError> {
    resolve_session(db, jar).await?.ok_or(AuthError::Unauthorized)
}

/// Extractor requiring a valid signed and active (non-revoked) session.
#[derive(Debug, Clone)]
pub struct AuthSession {
    pub user: UserPublic,
    pub session_id: String,
}

impl<S> FromRequestParts<S> for AuthSession
where
    S: Send + Sync,
    AuthState: FromRef<S>,
    Key: FromRef<S>,
{
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let jar = SignedCookieJar::<Key>::from_request_parts(parts, state)
            .await
            .map_err(|_| AuthError::Unauthorized)?;
        let auth_state = AuthState::from_ref(state);
        let (user, session_id) = require_session(&auth_state.db, &jar).await?;
        Ok(Self { user, session_id })
    }
}

/// Extractor that requires a valid signed session cookie and resolves the user from DB.
#[derive(Debug, Clone)]
pub struct AuthUser(pub UserPublic);

impl<S> FromRequestParts<S> for AuthUser
where
    S: Send + Sync,
    AuthState: FromRef<S>,
    Key: FromRef<S>,
{
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let session = AuthSession::from_request_parts(parts, state).await?;
        Ok(Self(session.user))
    }
}

/// Non-panicking extractor for client IP. Only trusts `X-Forwarded-For` when `trust_proxy` is enabled.
#[derive(Debug, Clone)]
pub struct ClientIp(pub String);

impl<S> FromRequestParts<S> for ClientIp
where
    S: Send + Sync,
    AuthState: FromRef<S>,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let trust_proxy = AuthState::from_ref(state).trust_proxy;
        if trust_proxy
            && let Some(forwarded) = parts
                .headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.split(',').next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            return Ok(Self(forwarded.to_string()));
        }

        if let Some(ConnectInfo(addr)) = parts.extensions.get::<ConnectInfo<SocketAddr>>() {
            return Ok(Self(addr.ip().to_string()));
        }

        Ok(Self("local".to_string()))
    }
}

#[derive(Debug, Deserialize)]
struct CredentialsRequest {
    username: String,
    password: String,
}

#[derive(Debug, Serialize)]
struct AuthUserResponse {
    user: Option<UserPublic>,
}

fn has_forbidden_username_char(ch: char) -> bool {
    ch.is_control() || matches!(ch, '<' | '>' | '&' | '"' | '\'' | '/' | '\\')
}

fn validate_credentials(username: &str, password: &str) -> Result<String, AuthError> {
    let trimmed = username.trim();
    let username_len = trimmed.chars().count();
    if !(2..=24).contains(&username_len) {
        return Err(AuthError::Validation("用户名长度需在 2 到 24 个字符之间".to_string()));
    }
    if trimmed.chars().any(has_forbidden_username_char) {
        return Err(AuthError::Validation(
            "用户名不能包含控制字符或 < > & \" ' / \\ 等特殊符号".to_string(),
        ));
    }
    let password_len = password.chars().count();
    if password_len < 4 {
        return Err(AuthError::Validation("密码长度至少为 4 个字符".to_string()));
    }
    if password_len > 128 {
        return Err(AuthError::Validation("密码长度不能超过 128 个字符".to_string()));
    }
    Ok(trimmed.to_string())
}

pub fn auth_router<S>() -> Router<S>
where
    S: Clone + Send + Sync + 'static,
    AuthState: FromRef<S>,
    Key: FromRef<S>,
{
    Router::new()
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
}

async fn create_user_session(db: &Database, user_id: &str) -> Result<String, AuthError> {
    let session_id = Uuid::new_v4().to_string();
    let session = SessionRecord {
        id: session_id.clone(),
        user_id: user_id.to_string(),
        expires_at: Utc::now() + ChronoDuration::days(SESSION_TTL_DAYS),
    };
    db.create_session(&session).await?;
    Ok(session_id)
}

async fn register(
    State(auth): State<AuthState>,
    ClientIp(ip): ClientIp,
    jar: SignedCookieJar,
    Json(req): Json<CredentialsRequest>,
) -> Result<(SignedCookieJar, Json<AuthUserResponse>), AuthError> {
    if !auth.register_limiter.check_and_record(&format!("reg:{ip}")) {
        return Err(AuthError::RateLimited);
    }

    let username = validate_credentials(&req.username, &req.password)?;
    let password_hash = hash_password(req.password).await?;

    let user = User {
        id: Uuid::new_v4().to_string(),
        username: username.clone(),
        password_hash,
        created_at: Utc::now(),
    };

    auth.db.create_user(&user).await.map_err(|err| match err {
        DbError::UsernameTaken => AuthError::UsernameTaken,
        other => AuthError::Db(other),
    })?;

    let session_id = create_user_session(&auth.db, &user.id).await?;
    let jar = jar.add(make_session_cookie(&user.id, &session_id, auth.cookie_secure));
    Ok((
        jar,
        Json(AuthUserResponse {
            user: Some(UserPublic {
                id: user.id,
                username: user.username,
            }),
        }),
    ))
}

async fn login(
    State(auth): State<AuthState>,
    ClientIp(ip): ClientIp,
    jar: SignedCookieJar,
    Json(req): Json<CredentialsRequest>,
) -> Result<(SignedCookieJar, Json<AuthUserResponse>), AuthError> {
    let trimmed = req.username.trim();
    if !auth.rate_limiter.is_allowed(&ip, trimmed) {
        return Err(AuthError::RateLimited);
    }

    if trimmed.is_empty() || req.password.is_empty() {
        auth.rate_limiter.record_failure(&ip, trimmed);
        return Err(AuthError::InvalidCredentials);
    }

    let Some(user) = auth.db.find_user_by_username(trimmed).await? else {
        if !auth.dummy_hash.is_empty() {
            let _ = verify_password(req.password, (*auth.dummy_hash).clone()).await;
        }
        auth.rate_limiter.record_failure(&ip, trimmed);
        return Err(AuthError::InvalidCredentials);
    };

    let valid = verify_password(req.password, user.password_hash).await?;
    if !valid {
        auth.rate_limiter.record_failure(&ip, trimmed);
        return Err(AuthError::InvalidCredentials);
    }

    let session_id = create_user_session(&auth.db, &user.id).await?;
    let jar = jar.add(make_session_cookie(&user.id, &session_id, auth.cookie_secure));
    Ok((
        jar,
        Json(AuthUserResponse {
            user: Some(UserPublic {
                id: user.id,
                username: user.username,
            }),
        }),
    ))
}

async fn logout(
    State(auth): State<AuthState>,
    jar: SignedCookieJar,
) -> (SignedCookieJar, Json<serde_json::Value>) {
    if let Some((_, session_id)) = extract_session_tokens(&jar) {
        let _ = auth.db.delete_session(&session_id).await;
        let _ = auth.logout_tx.send(session_id);
    }
    let jar = jar.add(make_logout_cookie(auth.cookie_secure));
    (jar, Json(serde_json::json!({ "ok": true })))
}

async fn me(
    State(auth): State<AuthState>,
    jar: SignedCookieJar,
) -> Result<Json<AuthUserResponse>, AuthError> {
    let user = resolve_session_user(&auth.db, &jar).await?;
    Ok(Json(AuthUserResponse { user }))
}
