-- v7: duplicate sets, rebuilt (the v1 tables were never used).
-- match_key: "exact:<full hash>" or "likely:<title>|<author>|<family>", so a
-- rescan finds the same set and Subbu's decisions survive.
DROP TABLE IF EXISTS duplicate_members;
DROP TABLE IF EXISTS duplicate_sets;

CREATE TABLE duplicate_sets (
    id         INTEGER PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('exact', 'likely')),
    match_key  TEXT NOT NULL UNIQUE,
    -- ignored: "Not duplicates" for the whole set; it never comes back.
    status     TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'ignored')),
    created_at INTEGER NOT NULL
);

CREATE TABLE duplicate_members (
    set_id   INTEGER NOT NULL REFERENCES duplicate_sets(id) ON DELETE CASCADE,
    file_id  INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    item_id  INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    -- NULL until Subbu decides. not_duplicate: this file is left out of the set for good.
    decision TEXT CHECK (decision IN ('keep', 'other_format', 'not_duplicate')),
    PRIMARY KEY (set_id, file_id)
);
CREATE INDEX duplicate_members_file ON duplicate_members(file_id);
