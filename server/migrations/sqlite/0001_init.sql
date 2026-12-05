-- SQLite initial schema (mirrors PostgreSQL schema for seamless migration)
CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY NOT NULL,
    username TEXT NOT NULL UNIQUE COLLATE NOCASE,
    password_hash TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_users_username ON users (username);

CREATE TABLE IF NOT EXISTS match_records (
    id TEXT PRIMARY KEY NOT NULL,
    room_code TEXT NOT NULL,
    game_type TEXT NOT NULL,
    players_json TEXT NOT NULL,
    outcome_json TEXT NOT NULL,
    finished_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_match_records_finished_at ON match_records (finished_at);
