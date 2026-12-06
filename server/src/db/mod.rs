pub mod postgres;
pub mod sqlite;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use self::postgres::PostgresStore;
use self::sqlite::SqliteStore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub username: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    pub user_id: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRecord {
    pub id: String,
    pub room_code: String,
    pub game_type: String,
    pub players_json: String,
    pub outcome_json: String,
    pub steps_json: String,
    pub finished_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct MatchSummaryRow {
    pub id: String,
    pub room_code: String,
    pub game_type: String,
    pub players_json: String,
    pub outcome_json: String,
    pub step_count: usize,
    pub allow_spectators: bool,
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

#[derive(Debug, Clone)]
pub enum Database {
    Sqlite(SqliteStore),
    Postgres(PostgresStore),
}

impl Database {
    /// Connects to PostgreSQL when `database_url` starts with `postgres://` or `postgresql://`,
    /// and SQLite otherwise, running the matching SQLx migrations automatically.
    pub async fn connect(database_url: &str) -> Result<Self, DbError> {
        let trimmed = database_url.trim();
        if trimmed.starts_with("postgres://") || trimmed.starts_with("postgresql://") {
            Ok(Self::Postgres(PostgresStore::connect(trimmed).await?))
        } else {
            Ok(Self::Sqlite(SqliteStore::connect(trimmed).await?))
        }
    }

    pub async fn list_match_records(&self, limit: i64) -> Result<Vec<MatchRecord>, DbError> {
        match self {
            Self::Sqlite(store) => store.list_match_records(limit).await,
            Self::Postgres(store) => store.list_match_records(limit).await,
        }
    }

    pub async fn get_match_record(&self, id: &str) -> Result<Option<MatchRecord>, DbError> {
        match self {
            Self::Sqlite(store) => store.get_match_record(id).await,
            Self::Postgres(store) => store.get_match_record(id).await,
        }
    }

    pub async fn save_match_record_with_meta(
        &self,
        record: &MatchRecord,
        allow_spectators: bool,
        step_count: usize,
    ) -> Result<(), DbError> {
        match self {
            Self::Sqlite(store) => {
                store
                    .save_match_record_with_meta(record, allow_spectators, step_count)
                    .await
            }
            Self::Postgres(store) => {
                store
                    .save_match_record_with_meta(record, allow_spectators, step_count)
                    .await
            }
        }
    }

    pub async fn list_match_summaries(&self, limit: i64) -> Result<Vec<MatchSummaryRow>, DbError> {
        match self {
            Self::Sqlite(store) => store.list_match_summaries(limit).await,
            Self::Postgres(store) => store.list_match_summaries(limit).await,
        }
    }

    pub async fn get_match_record_with_visibility(
        &self,
        id: &str,
    ) -> Result<Option<(MatchRecord, bool)>, DbError> {
        match self {
            Self::Sqlite(store) => store.get_match_record_with_visibility(id).await,
            Self::Postgres(store) => store.get_match_record_with_visibility(id).await,
        }
    }

    pub async fn create_session(&self, session: &SessionRecord) -> Result<(), DbError> {
        match self {
            Self::Sqlite(store) => store.create_session(session).await,
            Self::Postgres(store) => store.create_session(session).await,
        }
    }

    pub async fn find_session(&self, id: &str) -> Result<Option<SessionRecord>, DbError> {
        match self {
            Self::Sqlite(store) => store.find_session(id).await,
            Self::Postgres(store) => store.find_session(id).await,
        }
    }

    pub async fn delete_session(&self, id: &str) -> Result<(), DbError> {
        match self {
            Self::Sqlite(store) => store.delete_session(id).await,
            Self::Postgres(store) => store.delete_session(id).await,
        }
    }
}

#[async_trait]
impl Storage for Database {
    async fn create_user(&self, user: &User) -> Result<(), DbError> {
        match self {
            Self::Sqlite(store) => store.create_user(user).await,
            Self::Postgres(store) => store.create_user(user).await,
        }
    }

    async fn find_user_by_username(&self, username: &str) -> Result<Option<User>, DbError> {
        match self {
            Self::Sqlite(store) => store.find_user_by_username(username).await,
            Self::Postgres(store) => store.find_user_by_username(username).await,
        }
    }

    async fn find_user_by_id(&self, id: &str) -> Result<Option<User>, DbError> {
        match self {
            Self::Sqlite(store) => store.find_user_by_id(id).await,
            Self::Postgres(store) => store.find_user_by_id(id).await,
        }
    }

    async fn save_match_record(&self, record: &MatchRecord) -> Result<(), DbError> {
        match self {
            Self::Sqlite(store) => store.save_match_record(record).await,
            Self::Postgres(store) => store.save_match_record(record).await,
        }
    }

    async fn health_check(&self) -> Result<(), DbError> {
        match self {
            Self::Sqlite(store) => store.health_check().await,
            Self::Postgres(store) => store.health_check().await,
        }
    }

    fn backend_name(&self) -> &'static str {
        match self {
            Self::Sqlite(store) => store.backend_name(),
            Self::Postgres(store) => store.backend_name(),
        }
    }
}
