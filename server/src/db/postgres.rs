use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};

use super::{DbError, MatchRecord, Storage, User};

#[derive(Debug, Clone)]
pub struct PostgresStore {
    pool: PgPool,
}

impl PostgresStore {
    pub async fn connect(database_url: &str) -> Result<Self, DbError> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(database_url)
            .await?;

        sqlx::migrate!("./migrations/postgres").run(&pool).await?;

        Ok(Self { pool })
    }

    pub async fn list_match_records(&self, limit: i64) -> Result<Vec<MatchRecord>, DbError> {
        let rows = sqlx::query(
            "SELECT id, room_code, game_type, players_json, outcome_json, steps_json, finished_at \
             FROM match_records \
             ORDER BY finished_at DESC \
             LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(row_to_match_record).collect()
    }

    pub async fn get_match_record(&self, id: &str) -> Result<Option<MatchRecord>, DbError> {
        let row = sqlx::query(
            "SELECT id, room_code, game_type, players_json, outcome_json, steps_json, finished_at \
             FROM match_records \
             WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        row.map(row_to_match_record).transpose()
    }
}

#[async_trait]
impl Storage for PostgresStore {
    async fn create_user(&self, user: &User) -> Result<(), DbError> {
        let result = sqlx::query(
            "INSERT INTO users (id, username, password_hash, created_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(&user.id)
        .bind(&user.username)
        .bind(&user.password_hash)
        .bind(user.created_at.to_rfc3339())
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => {
                Err(DbError::UsernameTaken)
            }
            Err(err) => Err(DbError::Sqlx(err)),
        }
    }

    async fn find_user_by_username(&self, username: &str) -> Result<Option<User>, DbError> {
        let row = sqlx::query(
            "SELECT id, username, password_hash, created_at \
             FROM users \
             WHERE LOWER(username) = LOWER($1)",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        row.map(row_to_user).transpose()
    }

    async fn find_user_by_id(&self, id: &str) -> Result<Option<User>, DbError> {
        let row = sqlx::query(
            "SELECT id, username, password_hash, created_at \
             FROM users \
             WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        row.map(row_to_user).transpose()
    }

    async fn save_match_record(&self, record: &MatchRecord) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO match_records \
             (id, room_code, game_type, players_json, outcome_json, steps_json, finished_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&record.id)
        .bind(&record.room_code)
        .bind(&record.game_type)
        .bind(&record.players_json)
        .bind(&record.outcome_json)
        .bind(&record.steps_json)
        .bind(record.finished_at.to_rfc3339())
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    async fn health_check(&self) -> Result<(), DbError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "postgres"
    }
}

fn parse_rfc3339(value: &str) -> Result<DateTime<Utc>, DbError> {
    DateTime::parse_from_rfc3339(value)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|err| DbError::InvalidData(format!("invalid timestamp '{value}': {err}")))
}

fn row_to_user(row: sqlx::postgres::PgRow) -> Result<User, DbError> {
    let created_raw: String = row.try_get("created_at")?;
    Ok(User {
        id: row.try_get("id")?,
        username: row.try_get("username")?,
        password_hash: row.try_get("password_hash")?,
        created_at: parse_rfc3339(&created_raw)?,
    })
}

fn row_to_match_record(row: sqlx::postgres::PgRow) -> Result<MatchRecord, DbError> {
    let finished_raw: String = row.try_get("finished_at")?;
    Ok(MatchRecord {
        id: row.try_get("id")?,
        room_code: row.try_get("room_code")?,
        game_type: row.try_get("game_type")?,
        players_json: row.try_get("players_json")?,
        outcome_json: row.try_get("outcome_json")?,
        steps_json: row.try_get("steps_json")?,
        finished_at: parse_rfc3339(&finished_raw)?,
    })
}
