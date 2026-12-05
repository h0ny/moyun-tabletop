-- PostgreSQL initial schema (mirrors SQLite schema for seamless switching via DATABASE_URL)
CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY NOT NULL,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_users_username_lower ON users (LOWER(username));

CREATE TABLE IF NOT EXISTS match_records (
    id TEXT PRIMARY KEY NOT NULL,
    room_code TEXT NOT NULL,
    game_type TEXT NOT NULL,
    players_json TEXT NOT NULL,
    outcome_json TEXT NOT NULL,
    finished_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_match_records_finished_at ON match_records (finished_at);
