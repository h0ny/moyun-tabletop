-- Server-side revocable sessions and match visibility/step_count metadata
CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sessions_user_id ON sessions (user_id);

ALTER TABLE match_records ADD COLUMN allow_spectators BOOLEAN NOT NULL DEFAULT TRUE;
ALTER TABLE match_records ADD COLUMN step_count INTEGER;
