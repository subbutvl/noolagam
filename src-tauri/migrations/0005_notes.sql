-- Highlights (with an optional note) and bookmarks, for every kind of book.
-- locator: an EPUB CFI (a range for highlights), "page:N", or seconds for audio.
CREATE TABLE notes (
  id         INTEGER PRIMARY KEY,
  item_id    INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('highlight', 'bookmark')),
  locator    TEXT NOT NULL,
  label      TEXT,
  quote      TEXT,
  note       TEXT,
  color      TEXT NOT NULL DEFAULT 'yellow',
  percent    REAL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX notes_item ON notes(item_id, percent);
