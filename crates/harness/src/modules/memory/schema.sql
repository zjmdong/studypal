-- Facts keep their source identifiers even after a source conversation is removed.
CREATE TABLE memory_items (
    id TEXT PRIMARY KEY NOT NULL,
    text TEXT NOT NULL CHECK(length(trim(text)) BETWEEN 1 AND 120),
    type TEXT NOT NULL CHECK(type IN ('profile','goal','preference','habit','weakness','strength','event','note')),
    scope TEXT NOT NULL DEFAULT 'global' CHECK(scope='global' OR scope GLOB 'project:?*'),
    tags TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(tags) AND json_type(tags)='array'),
    importance REAL NOT NULL DEFAULT 0.5 CHECK(importance BETWEEN 0 AND 1),
    confidence REAL NOT NULL DEFAULT 0.5 CHECK(confidence BETWEEN 0 AND 1),
    sources TEXT NOT NULL CHECK(json_valid(sources) AND json_type(sources)='array' AND json_array_length(sources)>0),
    valid_from INTEGER NOT NULL,
    valid_to INTEGER,
    superseded_by TEXT REFERENCES memory_items(id) ON DELETE SET NULL,
    status TEXT NOT NULL DEFAULT 'active' CHECK(status IN ('active','superseded','deleted','pinned')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    last_used_at INTEGER,
    use_count INTEGER NOT NULL DEFAULT 0,
    embedding BLOB,
    embed_model TEXT
);
CREATE INDEX memory_active ON memory_items(status,scope,type,updated_at);
CREATE TABLE memory_history (
    item_id TEXT NOT NULL REFERENCES memory_items(id) ON DELETE CASCADE,
    version INTEGER NOT NULL CHECK(version>0),
    text TEXT NOT NULL,
    changed_at INTEGER NOT NULL,
    reason TEXT NOT NULL,
    PRIMARY KEY(item_id,version)
);
CREATE TABLE memory_episodes (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    started_at INTEGER NOT NULL,
    ended_at INTEGER NOT NULL CHECK(ended_at>=started_at),
    summary_json TEXT NOT NULL CHECK(json_valid(summary_json) AND json_type(summary_json)='object'),
    embedding BLOB,
    embed_model TEXT,
    UNIQUE(conversation_id,ended_at)
);
CREATE INDEX episodes_by_project ON memory_episodes(project_id,ended_at);
-- A local derived index, excluded from the change log.
CREATE VIRTUAL TABLE memory_fts USING fts5(kind UNINDEXED,ref_id UNINDEXED,tokens, tokenize='unicode61');
CREATE TRIGGER remove_item_tokens AFTER DELETE ON memory_items BEGIN
    DELETE FROM memory_fts WHERE kind='item' AND ref_id=OLD.id;
END;
CREATE TRIGGER remove_episode_tokens AFTER DELETE ON memory_episodes BEGIN
    DELETE FROM memory_fts WHERE kind='episode' AND ref_id=OLD.id;
END;
