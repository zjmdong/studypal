-- Local derived data only. Previously encoded rows have no exact encoding date.
CREATE TABLE vector_dates (
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    PRIMARY KEY(kind, id)
) WITHOUT ROWID;
CREATE TABLE projection_version (revision INTEGER NOT NULL);
INSERT INTO projection_version VALUES(0);
INSERT INTO vector_dates
SELECT 'item', id, created_at FROM memory_items WHERE embedding IS NOT NULL;

CREATE TRIGGER item_vector_insert AFTER INSERT ON memory_items BEGIN
    INSERT INTO vector_dates
    SELECT 'item', NEW.id, CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE NEW.embedding IS NOT NULL;
    UPDATE projection_version SET revision = revision + 1;
END;
CREATE TRIGGER item_vector_update
AFTER UPDATE OF embedding, embed_model, status, valid_from, valid_to, text ON memory_items BEGIN
    DELETE FROM vector_dates WHERE kind = 'item' AND id = OLD.id AND NEW.embedding IS NULL;
    INSERT INTO vector_dates
    SELECT 'item', NEW.id, CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE OLD.embedding IS NULL AND NEW.embedding IS NOT NULL;
    UPDATE projection_version SET revision = revision + 1;
END;
CREATE TRIGGER item_vector_delete AFTER DELETE ON memory_items BEGIN
    DELETE FROM vector_dates WHERE kind = 'item' AND id = OLD.id;
    UPDATE projection_version SET revision = revision + 1;
END;

INSERT INTO vector_dates
SELECT 'episode', id, ended_at FROM memory_episodes WHERE embedding IS NOT NULL;

CREATE TRIGGER episode_vector_insert AFTER INSERT ON memory_episodes BEGIN
    INSERT INTO vector_dates
    SELECT 'episode', NEW.id, CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE NEW.embedding IS NOT NULL;
    UPDATE projection_version SET revision = revision + 1;
END;
CREATE TRIGGER episode_vector_update
AFTER UPDATE OF embedding, embed_model, summary_json ON memory_episodes BEGIN
    DELETE FROM vector_dates WHERE kind = 'episode' AND id = OLD.id AND NEW.embedding IS NULL;
    INSERT INTO vector_dates
    SELECT 'episode', NEW.id, CAST(unixepoch('subsec') * 1000 AS INTEGER)
    WHERE OLD.embedding IS NULL AND NEW.embedding IS NOT NULL;
    UPDATE projection_version SET revision = revision + 1;
END;
CREATE TRIGGER episode_vector_delete AFTER DELETE ON memory_episodes BEGIN
    DELETE FROM vector_dates WHERE kind = 'episode' AND id = OLD.id;
    UPDATE projection_version SET revision = revision + 1;
END;
