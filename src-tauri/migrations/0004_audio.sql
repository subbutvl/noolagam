-- Length of each audio track, filled the first time an audiobook is played.
ALTER TABLE files ADD COLUMN duration_ms INTEGER;
