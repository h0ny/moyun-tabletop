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
use chrono::Utc;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::db::{Database, DbError, Storage, User};
use crate::protocol::UserPublic;

pub const SESSION_COOKIE_NAME: &str = "game_session";
const SESSION_TTL_DAYS: i64 = 7;
const SECRET_KEY_LEN: usize = 64;
const DEFAULT_MAX_LOGIN_ATTEMPTS: usize = 12;
const DEFAULT_RATE_WINDOW: Duration = Duration::from_secs(60);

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
    #[error("登录尝试过于频繁，请稍后再试")]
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
pub struct LoginRateLimiter {
    attempts: DashMap<String, VecDeque<Instant>>,
    max_attempts: usize,
    window: Duration,
}

impl Default for LoginRateLimiter {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_LOGIN_ATTEMPTS, DEFAULT_RATE_WINDOW)
    }
}

impl LoginRateLimiter {
    pub fn new(max_attempts: usize, window: Duration) -> Self {
        Self {
            attempts: DashMap::new(),
            max_attempts,
            window,
        }
    }

    /// Checks whether the IP or username is currently below the failed-login rate limit.
    pub fn is_allowed(&self, ip: &str, username: &str) -> bool {
        let now = Instant::now();
        let ip_key = format!("ip:{ip}");
        let user_key = format!("user:{}", username.trim().to_lowercase());
        self.bucket_allows(&ip_key, now) && self.bucket_allows(&user_key, now)
    }

    /// Records a failed login attempt for rate-limiting purposes.
    pub fn record_failure(&self, ip: &str, username: &str) {
        let now = Instant::now();
        let ip_key = format!("ip:{ip}");
        let user_key = format!("user:{}", username.trim().to_lowercase());
        self.record(&ip_key, now);
        self.record(&user_key, now);
    }

    /// Checks whether the IP or username has exceeded the rate limit, recording this attempt
    /// when permitted.
    pub fn check_and_record(&self, ip: &str, username: &str) -> bool {
        if !self.is_allowed(ip, username) {
            return false;
        }
        self.record_failure(ip, username);
        true
    }

    fn bucket_allows(&self, key: &str, now: Instant) -> bool {
        let Some(mut entry) = self.attempts.get_mut(key) else {
            return true;
        };
        let queue = entry.value_mut();
        while let Some(&front) = queue.front() {
            if now.duration_since(front) >= self.window {
                queue.pop_front();
            } else {
                break;
            }
        }
        queue.len() < self.max_attempts
    }

    fn record(&self, key: &str, now: Instant) {
        let mut entry = self.attempts.entry(key.to_string()).or_default();
        let queue = entry.value_mut();
        while let Some(&front) = queue.front() {
            if now.duration_since(front) >= self.window {
                queue.pop_front();
            } else {
                break;
            }
        }
        queue.push_back(now);
    }
}

#[derive(Clone)]
pub struct AuthState {
    pub db: Database,
    pub cookie_key: Key,
    pub rate_limiter: Arc<LoginRateLimiter>,
}

impl AuthState {
    pub fn new(db: Database, cookie_key: Key) -> Self {
        Self {
            db,
            cookie_key,
            rate_limiter: Arc::new(LoginRateLimiter::default()),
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
    std::fs::write(&key_path, secret)?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))?;
    }

    Ok(Key::from(&secret))
}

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

pub fn make_session_cookie(user_id: &str) -> Cookie<'static> {
    let expires_at = Utc::now().timestamp() + SESSION_TTL_DAYS * 86_400;
    let value = format!("{user_id}|{expires_at}");
    Cookie::build((SESSION_COOKIE_NAME, value))
        .http_only(true)
        .same_site(SameSite::Lax)
        .path("/")
        .max_age(time::Duration::days(SESSION_TTL_DAYS))
        .secure(false)
        .build()
}

pub fn make_logout_cookie() -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE_NAME, ""))
        .http_only(true)
        .same_site(SameSite::Lax)
        .path("/")
        .max_age(time::Duration::ZERO)
        .secure(false)
        .build()
}

pub fn extract_session_user_id(jar: &SignedCookieJar) -> Option<String> {
    let cookie = jar.get(SESSION_COOKIE_NAME)?;
    let (user_id, exp_str) = cookie.value().split_once('|')?;
    let exp_ts: i64 = exp_str.parse().ok()?;
    if user_id.is_empty() || exp_ts <= Utc::now().timestamp() {
        return None;
    }
    Some(user_id.to_string())
}

pub async fn resolve_session_user(
    db: &Database,
    jar: &SignedCookieJar,
) -> Result<Option<UserPublic>, AuthError> {
    let Some(user_id) = extract_session_user_id(jar) else {
        return Ok(None);
    };

    let user = db.find_user_by_id(&user_id).await?;
    Ok(user.map(|u| UserPublic {
        id: u.id,
        username: u.username,
    }))
}

pub async fn require_session_user(
    db: &Database,
    jar: &SignedCookieJar,
) -> Result<UserPublic, AuthError> {
    resolve_session_user(db, jar)
        .await?
        .ok_or(AuthError::Unauthorized)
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
        let jar = SignedCookieJar::<Key>::from_request_parts(parts, state)
            .await
            .map_err(|_| AuthError::Unauthorized)?;
        let auth_state = AuthState::from_ref(state);
        let user = require_session_user(&auth_state.db, &jar).await?;
        Ok(Self(user))
    }
}

/// Non-panicking extractor for client IP (works with or without `ConnectInfo`).
#[derive(Debug, Clone)]
pub struct ClientIp(pub String);

impl<S> FromRequestParts<S> for ClientIp
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        if let Some(ConnectInfo(addr)) = parts.extensions.get::<ConnectInfo<SocketAddr>>() {
            return Ok(Self(addr.ip().to_string()));
        }

        if let Some(forwarded) = parts
            .headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(',').next())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(Self(forwarded.to_string()));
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

fn validate_credentials(username: &str, password: &str) -> Result<String, AuthError> {
    let trimmed = username.trim();
    let username_len = trimmed.chars().count();
    if !(2..=24).contains(&username_len) {
        return Err(AuthError::Validation("用户名长度需在 2 到 24 个字符之间".to_string()));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AuthError::Validation("用户名包含非法控制字符".to_string()));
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

async fn register(
    State(auth): State<AuthState>,
    jar: SignedCookieJar,
    Json(req): Json<CredentialsRequest>,
) -> Result<(SignedCookieJar, Json<AuthUserResponse>), AuthError> {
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

    let jar = jar.add(make_session_cookie(&user.id));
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
        auth.rate_limiter.record_failure(&ip, trimmed);
        return Err(AuthError::InvalidCredentials);
    };

    let valid = verify_password(req.password, user.password_hash).await?;
    if !valid {
        auth.rate_limiter.record_failure(&ip, trimmed);
        return Err(AuthError::InvalidCredentials);
    }

    let jar = jar.add(make_session_cookie(&user.id));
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

async fn logout(jar: SignedCookieJar) -> (SignedCookieJar, Json<serde_json::Value>) {
    let jar = jar.add(make_logout_cookie());
    (jar, Json(serde_json::json!({ "ok": true })))
}

async fn me(
    State(auth): State<AuthState>,
    jar: SignedCookieJar,
) -> Result<Json<AuthUserResponse>, AuthError> {
    let user = resolve_session_user(&auth.db, &jar).await?;
    Ok(Json(AuthUserResponse { user }))
}
