-- Reading and listening sessions, logged from phase 2 for the phase 5 reports.
CREATE TABLE sessions (
    id           INTEGER PRIMARY KEY,
    item_id      INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    started_at   INTEGER NOT NULL,
    seconds      INTEGER NOT NULL,
    from_locator TEXT,
    to_locator   TEXT,
    kind         TEXT NOT NULL CHECK (kind IN ('read', 'listen'))
);
CREATE INDEX sessions_item ON sessions(item_id);
CREATE INDEX sessions_started ON sessions(started_at);
