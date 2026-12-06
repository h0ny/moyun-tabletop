use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{Row, SqlitePool};

use super::{
    clamp_match_limit, count_steps_in_json, DbError, MatchRecord, MatchSummaryRow, SessionRecord,
    Storage, User,
};

#[derive(Debug, Clone)]
pub struct SqliteStore {
    pool: SqlitePool,
}

impl SqliteStore {
    pub async fn connect(database_url: &str) -> Result<Self, DbError> {
        let normalized = normalize_sqlite_url(database_url);
        let is_memory = is_in_memory_url(&normalized);

        if !is_memory {
            ensure_parent_dir(&normalized).await?;
        }

        let options = SqliteConnectOptions::from_str(&normalized)?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(5))
            .foreign_keys(true);

        let pool_builder = if is_memory {
            // In-memory SQLite databases live per-connection; never evict the sole connection.
            SqlitePoolOptions::new()
                .max_connections(1)
                .min_connections(1)
                .idle_timeout(None)
                .max_lifetime(None)
        } else {
            SqlitePoolOptions::new().max_connections(5)
        };

        let pool = pool_builder.connect_with(options).await?;

        sqlx::migrate!("./migrations/sqlite").run(&pool).await?;

        Ok(Self { pool })
    }

    pub async fn list_match_records(&self, limit: i64) -> Result<Vec<MatchRecord>, DbError> {
        let limit = clamp_match_limit(limit);
        let rows = sqlx::query(
            "SELECT id, room_code, game_type, players_json, outcome_json, steps_json, finished_at \
             FROM match_records \
             ORDER BY finished_at DESC \
             LIMIT ?",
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
             WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        row.map(row_to_match_record).transpose()
    }

    pub async fn save_match_record_with_meta(
        &self,
        record: &MatchRecord,
        allow_spectators: bool,
        step_count: usize,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO match_records \
             (id, room_code, game_type, players_json, outcome_json, steps_json, step_count, allow_spectators, finished_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&record.id)
        .bind(&record.room_code)
        .bind(&record.game_type)
        .bind(&record.players_json)
        .bind(&record.outcome_json)
        .bind(&record.steps_json)
        .bind(step_count as i64)
        .bind(allow_spectators)
        .bind(record.finished_at.to_rfc3339())
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    pub async fn list_match_summaries(&self, limit: i64) -> Result<Vec<MatchSummaryRow>, DbError> {
        let limit = clamp_match_limit(limit);
        let rows = sqlx::query(
            "SELECT id, room_code, game_type, players_json, outcome_json, step_count, \
                    CASE WHEN step_count IS NULL THEN steps_json ELSE '[]' END AS legacy_steps_json, \
                    allow_spectators, finished_at \
             FROM match_records \
             ORDER BY finished_at DESC \
             LIMIT ?",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter().map(row_to_match_summary).collect()
    }

    pub async fn get_match_record_with_visibility(
        &self,
        id: &str,
    ) -> Result<Option<(MatchRecord, bool)>, DbError> {
        let row = sqlx::query(
            "SELECT id, room_code, game_type, players_json, outcome_json, steps_json, allow_spectators, finished_at \
             FROM match_records \
             WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        row.map(|r| {
            let allow_spectators: bool = r.try_get("allow_spectators")?;
            let rec = row_to_match_record(r)?;
            Ok((rec, allow_spectators))
        })
        .transpose()
    }

    pub async fn create_session(&self, session: &SessionRecord) -> Result<(), DbError> {
        sqlx::query("INSERT INTO sessions (id, user_id, expires_at) VALUES (?, ?, ?)")
            .bind(&session.id)
            .bind(&session.user_id)
            .bind(session.expires_at.to_rfc3339())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn find_session(&self, id: &str) -> Result<Option<SessionRecord>, DbError> {
        let row = sqlx::query("SELECT id, user_id, expires_at FROM sessions WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        row.map(row_to_session).transpose()
    }

    pub async fn delete_session(&self, id: &str) -> Result<(), DbError> {
        sqlx::query("DELETE FROM sessions WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[async_trait]
impl Storage for SqliteStore {
    async fn create_user(&self, user: &User) -> Result<(), DbError> {
        let result = sqlx::query(
            "INSERT INTO users (id, username, password_hash, created_at) VALUES (?, ?, ?, ?)",
        )
        .bind(&user.id)
        .bind(&user.username)
        .bind(&user.password_hash)
        .bind(user.created_at.to_rfc3339())
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(sqlx::Error::Database(db_err))
                if db_err.is_unique_violation() && db_err.message().contains("username") =>
            {
                Err(DbError::UsernameTaken)
            }
            Err(err) => Err(DbError::Sqlx(err)),
        }
    }

    async fn find_user_by_username(&self, username: &str) -> Result<Option<User>, DbError> {
        let row = sqlx::query(
            "SELECT id, username, password_hash, created_at \
             FROM users \
             WHERE username = ? COLLATE NOCASE",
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
             WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        row.map(row_to_user).transpose()
    }

    async fn save_match_record(&self, record: &MatchRecord) -> Result<(), DbError> {
        let step_count = count_steps_in_json(&record.steps_json)?;
        self.save_match_record_with_meta(record, false, step_count)
            .await
    }

    async fn health_check(&self) -> Result<(), DbError> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    fn backend_name(&self) -> &'static str {
        "sqlite"
    }
}

fn normalize_sqlite_url(database_url: &str) -> String {
    let trimmed = database_url.trim();
    if trimmed == ":memory:" {
        "sqlite::memory:".to_string()
    } else if trimmed.starts_with("sqlite:") {
        trimmed.to_string()
    } else {
        format!("sqlite://{trimmed}")
    }
}

fn is_in_memory_url(url: &str) -> bool {
    url.contains(":memory:") || url.contains("mode=memory")
}

async fn ensure_parent_dir(sqlite_url: &str) -> Result<(), DbError> {
    let without_scheme = sqlite_url
        .strip_prefix("sqlite://")
        .or_else(|| sqlite_url.strip_prefix("sqlite:"))
        .unwrap_or(sqlite_url);
    let path_str = without_scheme
        .split('?')
        .next()
        .unwrap_or(without_scheme);

    if path_str.is_empty() || path_str == ":memory:" {
        return Ok(());
    }

    if let Some(parent) = Path::new(path_str).parent()
        && !parent.as_os_str().is_empty()
    {
        tokio::fs::create_dir_all(parent).await?;
    }

    Ok(())
}

fn parse_rfc3339(value: &str) -> Result<DateTime<Utc>, DbError> {
    DateTime::parse_from_rfc3339(value)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|err| DbError::InvalidData(format!("invalid timestamp '{value}': {err}")))
}

fn row_to_user(row: sqlx::sqlite::SqliteRow) -> Result<User, DbError> {
    let created_raw: String = row.try_get("created_at")?;
    Ok(User {
        id: row.try_get("id")?,
        username: row.try_get("username")?,
        password_hash: row.try_get("password_hash")?,
        created_at: parse_rfc3339(&created_raw)?,
    })
}

fn row_to_match_record(row: sqlx::sqlite::SqliteRow) -> Result<MatchRecord, DbError> {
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

fn row_to_match_summary(row: sqlx::sqlite::SqliteRow) -> Result<MatchSummaryRow, DbError> {
    let finished_raw: String = row.try_get("finished_at")?;
    let stored_count: Option<i64> = row.try_get("step_count")?;
    let step_count = match stored_count {
        Some(n) if n >= 0 => n as usize,
        _ => {
            let legacy_steps: String = row.try_get("legacy_steps_json")?;
            count_steps_in_json(&legacy_steps).unwrap_or_else(|err| {
                tracing::warn!(error = %err, "legacy match record has malformed steps_json");
                0
            })
        }
    };
    Ok(MatchSummaryRow {
        id: row.try_get("id")?,
        room_code: row.try_get("room_code")?,
        game_type: row.try_get("game_type")?,
        players_json: row.try_get("players_json")?,
        outcome_json: row.try_get("outcome_json")?,
        step_count,
        allow_spectators: row.try_get("allow_spectators")?,
        finished_at: parse_rfc3339(&finished_raw)?,
    })
}

fn row_to_session(row: sqlx::sqlite::SqliteRow) -> Result<SessionRecord, DbError> {
    let expires_raw: String = row.try_get("expires_at")?;
    Ok(SessionRecord {
        id: row.try_get("id")?,
        user_id: row.try_get("user_id")?,
        expires_at: parse_rfc3339(&expires_raw)?,
    })
}
