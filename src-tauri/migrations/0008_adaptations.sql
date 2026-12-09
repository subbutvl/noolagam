-- v8: movie and TV adaptations of a book (manual now; Wikidata suggestions later).
CREATE TABLE adaptations (
    id         INTEGER PRIMARY KEY,
    item_id    INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    title      TEXT NOT NULL,
    type       TEXT NOT NULL CHECK (type IN ('movie', 'tv', 'web', 'play')),
    year       INTEGER,
    language   TEXT,
    url        TEXT,
    source     TEXT NOT NULL DEFAULT 'manual' CHECK (source IN ('manual', 'wikidata')),
    created_at INTEGER NOT NULL
);
CREATE INDEX adaptations_item ON adaptations(item_id);
