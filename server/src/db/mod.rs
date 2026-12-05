use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRecord {
    pub id: String,
    pub room_code: String,
    pub game_type: String,
    pub players_json: String,
    pub outcome_json: String,
    pub finished_at: DateTime<Utc>,
}

#[derive(Debug, Error)]
pub enum DbError {
    #[error("username already exists")]
    UsernameTaken,
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid data: {0}")]
    InvalidData(String),
}

#[async_trait]
pub trait Storage: Send + Sync {
    async fn create_user(&self, user: &User) -> Result<(), DbError>;
    async fn find_user_by_username(&self, username: &str) -> Result<Option<User>, DbError>;
    async fn find_user_by_id(&self, id: &str) -> Result<Option<User>, DbError>;
    async fn save_match_record(&self, record: &MatchRecord) -> Result<(), DbError>;
    async fn health_check(&self) -> Result<(), DbError>;
    fn backend_name(&self) -> &'static str;
}
