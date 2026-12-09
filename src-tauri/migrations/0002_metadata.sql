-- v2: metadata read from the files, and the extraction queue for the utility.

ALTER TABLE items ADD COLUMN series TEXT;          -- series name from the book's own metadata or filename
ALTER TABLE items ADD COLUMN series_index REAL;
ALTER TABLE items ADD COLUMN publisher TEXT;
ALTER TABLE items ADD COLUMN published TEXT;       -- as written in the book, e.g. 2004 or 2004-05-01

-- Cover and PDF-text work done by the Python utility, per file.
-- NULL = still to do; 'done' = processed (with or without a cover); 'failed' = gave up.
ALTER TABLE files ADD COLUMN extract_state TEXT;
CREATE INDEX files_extract_pending ON files(extract_state) WHERE extract_state IS NULL;
