-- The P0 tables (harness.md §3.1).
--
-- Every id is a UUIDv7 string. Times are Unix milliseconds. Pictures and files live in
-- the attachments/ directory; the tables hold their paths. model_messages is the history
-- the model sees and display_messages what the student sees: both are always kept.

CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    instructions TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    archived INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE conversations (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    title TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL CHECK (kind IN ('live', 'text')),
    capability TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX conversations_by_project ON conversations(project_id, updated_at);

CREATE TABLE turns (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    status TEXT CHECK (status IN ('ok', 'error', 'cancelled')),
    model TEXT NOT NULL DEFAULT '',
    capability TEXT NOT NULL DEFAULT '',
    input_tokens INTEGER,
    cached_tokens INTEGER,
    output_tokens INTEGER,
    credits INTEGER,
    latency_first_ms INTEGER,
    latency_total_ms INTEGER,
    error_code TEXT,
    UNIQUE (conversation_id, seq)
);

CREATE TABLE display_messages (
    id TEXT PRIMARY KEY,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    content_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX display_messages_by_turn ON display_messages(turn_id, created_at);

CREATE TABLE model_messages (
    id TEXT PRIMARY KEY,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content_json TEXT NOT NULL,
    UNIQUE (turn_id, seq)
);

CREATE TABLE attachments (
    id TEXT PRIMARY KEY,
    turn_id TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    mime TEXT NOT NULL,
    path TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT ''
);
CREATE INDEX attachments_by_turn ON attachments(turn_id);

CREATE TABLE checkpoints (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    from_seq INTEGER NOT NULL,
    to_seq INTEGER NOT NULL,
    summary_json TEXT NOT NULL,
    tokens INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE INDEX checkpoints_by_conversation ON checkpoints(conversation_id, to_seq);

CREATE TABLE settings_kv (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);

-- One row per insert, update or delete in a user table, for cloud sync later (C3).
-- Filled by triggers (created in Rust from USER_TABLES), so no write can skip it.
CREATE TABLE changelog (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    tbl TEXT NOT NULL,
    row_id TEXT NOT NULL,
    op TEXT NOT NULL CHECK (op IN ('insert', 'update', 'delete')),
    at INTEGER NOT NULL
);
