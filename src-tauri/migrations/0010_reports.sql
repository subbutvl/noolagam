-- v10: reports need when a book was finished and how many pages a session covered.
ALTER TABLE items ADD COLUMN finished_at INTEGER;
UPDATE items SET finished_at = COALESCE(last_opened_at, added_at) WHERE read_status = 'finished';
CREATE INDEX items_finished_at ON items(finished_at);
-- Every path that finishes a book (reader, player, details panel) goes through read_status.
CREATE TRIGGER items_finished AFTER UPDATE OF read_status ON items
WHEN NEW.read_status IS NOT OLD.read_status
BEGIN
    UPDATE items SET finished_at = CASE WHEN NEW.read_status = 'finished' THEN unixepoch() ELSE NULL END
    WHERE id = NEW.id;
END;
ALTER TABLE sessions ADD COLUMN pages INTEGER;
UPDATE sessions SET pages = abs(CAST(substr(to_locator, 6) AS INTEGER) - CAST(substr(from_locator, 6) AS INTEGER))
WHERE kind = 'read' AND from_locator LIKE 'page:%' AND to_locator LIKE 'page:%';
