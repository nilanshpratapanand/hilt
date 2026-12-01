CREATE TABLE IF NOT EXISTS installs (
  id TEXT PRIMARY KEY,
  created_day INTEGER NOT NULL,
  agreed INTEGER NOT NULL DEFAULT 0,
  disagreed INTEGER NOT NULL DEFAULT 0,
  spam_flags INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS reports (
  install TEXT NOT NULL,
  fix_id TEXT NOT NULL,
  build TEXT NOT NULL,
  game_id TEXT NOT NULL,
  outcome TEXT NOT NULL,
  applied_ok INTEGER NOT NULL,
  ran_secs INTEGER NOT NULL,
  hw_group TEXT NOT NULL,
  play_hours REAL NOT NULL,
  day INTEGER NOT NULL,
  ts INTEGER NOT NULL,
  PRIMARY KEY (install, fix_id, build)
);
CREATE INDEX IF NOT EXISTS reports_fix ON reports(fix_id);
CREATE INDEX IF NOT EXISTS reports_install ON reports(install);
CREATE TABLE IF NOT EXISTS comments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  install TEXT NOT NULL,
  fix_id TEXT NOT NULL,
  build TEXT NOT NULL,
  text TEXT NOT NULL,
  text_hash TEXT NOT NULL,
  day INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS comments_fix ON comments(fix_id);
CREATE INDEX IF NOT EXISTS comments_hash ON comments(text_hash);
CREATE TABLE IF NOT EXISTS comment_votes (
  comment_id INTEGER NOT NULL,
  voter TEXT NOT NULL,
  PRIMARY KEY (comment_id, voter)
);
CREATE TABLE IF NOT EXISTS ratelimit (
  key TEXT NOT NULL,
  day INTEGER NOT NULL,
  count INTEGER NOT NULL,
  PRIMARY KEY (key, day)
);
