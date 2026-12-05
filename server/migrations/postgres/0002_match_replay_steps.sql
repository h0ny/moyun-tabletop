-- Persist full step-by-step replay log for finished matches
ALTER TABLE match_records ADD COLUMN IF NOT EXISTS steps_json TEXT NOT NULL DEFAULT '[]';
