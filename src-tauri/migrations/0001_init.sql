-- Noolagam schema v1.
-- One SQLite file holds everything except the book files and the covers.
-- IDs are integers. Timestamps are UTC, in Unix seconds.

-- Folders Subbu added. A root remembers its drive by Windows volume serial
-- and label, so a drive that comes back under another letter is found again.
CREATE TABLE library_roots (
    id              INTEGER PRIMARY KEY,
    path            TEXT    NOT NULL,           -- last known absolute path, e.g. E:\Books
    label           TEXT,                       -- display name
    volume_serial   INTEGER,                    -- Windows volume serial number
    volume_label    TEXT,                       -- e.g. "Books HDD"
    volume_rel_path TEXT,                       -- path below the volume root, e.g. \Books
    enabled         INTEGER NOT NULL DEFAULT 1,
    last_scan_at    INTEGER,
    created_at      INTEGER NOT NULL
);

-- Paths or glob patterns to skip. root_id NULL = applies to every root.
CREATE TABLE exclude_rules (
    id      INTEGER PRIMARY KEY,
    root_id INTEGER REFERENCES library_roots(id) ON DELETE CASCADE,
    pattern TEXT NOT NULL
);

-- One row per file on disk. Paths are stored relative to the root, so a
-- drive letter change only updates library_roots.path.
CREATE TABLE files (
    id           INTEGER PRIMARY KEY,
    root_id      INTEGER NOT NULL REFERENCES library_roots(id) ON DELETE CASCADE,
    rel_path     TEXT    NOT NULL,
    size         INTEGER NOT NULL,
    mtime        INTEGER NOT NULL,
    sample_hash  TEXT,                          -- xxh3 of size + first and last 64 KB (the fingerprint)
    full_hash    TEXT,                          -- only computed to confirm a duplicate
    format       TEXT    NOT NULL,              -- epub, pdf, azw3, cbz, cbr, mp3, m4b, m4a
    status       TEXT    NOT NULL DEFAULT 'ok'
                 CHECK (status IN ('ok', 'missing', 'drm', 'error')),
    error        TEXT,
    thumbnail_path TEXT,                        -- relative to the covers folder, named by fingerprint
    scan_gen     INTEGER NOT NULL DEFAULT 0,    -- last scan generation that saw this file
    added_at     INTEGER NOT NULL,
    UNIQUE (root_id, rel_path)
);
CREATE INDEX files_sample_hash ON files(sample_hash);
CREATE INDEX files_status ON files(status);

-- One row per book, comic or audiobook. An audiobook may span many files.
CREATE TABLE items (
    id                INTEGER PRIMARY KEY,
    kind              TEXT NOT NULL
                      CHECK (kind IN ('ebook', 'comic', 'audiobook', 'magazine_issue')),
    source_url        TEXT,
    title             TEXT NOT NULL,
    sort_title        TEXT NOT NULL,
    language          TEXT,
    description       TEXT,
    pages_or_duration INTEGER,
    read_status       TEXT NOT NULL DEFAULT 'unread'
                      CHECK (read_status IN ('unread', 'reading', 'finished')),
    rating            INTEGER CHECK (rating BETWEEN 1 AND 5),
    notes             TEXT,
    added_at          INTEGER NOT NULL,
    last_opened_at    INTEGER,
    badges            TEXT NOT NULL DEFAULT ''   -- comma list: drm, legacy_tamil, image_only, error
);
CREATE INDEX items_sort_title ON items(sort_title COLLATE NOCASE);
CREATE INDEX items_added_at ON items(added_at);
CREATE INDEX items_last_opened ON items(last_opened_at);
CREATE INDEX items_kind ON items(kind);

CREATE TABLE item_files (
    item_id  INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    file_id  INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    track_no INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (item_id, file_id)
);
CREATE INDEX item_files_file ON item_files(file_id);

CREATE TABLE people (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL UNIQUE,
    sort_name TEXT NOT NULL
);

CREATE TABLE item_people (
    item_id   INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    person_id INTEGER NOT NULL REFERENCES people(id) ON DELETE CASCADE,
    role      TEXT NOT NULL CHECK (role IN ('author', 'narrator', 'editor')),
    position  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (item_id, person_id, role)
);
CREATE INDEX item_people_person ON item_people(person_id);

CREATE TABLE categories (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('category', 'tag')),
    parent_id  INTEGER REFERENCES categories(id) ON DELETE SET NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    UNIQUE (name, kind)
);

CREATE TABLE item_categories (
    item_id     INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    PRIMARY KEY (item_id, category_id)
);
CREATE INDEX item_categories_cat ON item_categories(category_id);

-- Folder name to category mapping, e.g. \Novels\Tamil -> Tamil, Novels.
CREATE TABLE folder_category_rules (
    id          INTEGER PRIMARY KEY,
    folder_name TEXT NOT NULL,
    category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE
);

-- Series and magazine groups. Virtual: they never move files.
CREATE TABLE groups (
    id     INTEGER PRIMARY KEY,
    type   TEXT NOT NULL CHECK (type IN ('series', 'magazine')),
    name   TEXT NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('suggested', 'manual')),
    status TEXT NOT NULL CHECK (status IN ('suggested', 'accepted', 'rejected'))
);

CREATE TABLE group_members (
    group_id   INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    item_id    INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    position   REAL,
    issue_date TEXT,
    PRIMARY KEY (group_id, item_id)
);

CREATE TABLE media_links (
    id            INTEGER PRIMARY KEY,
    ebook_item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    audio_item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    created_at    INTEGER NOT NULL,
    UNIQUE (ebook_item_id, audio_item_id)
);

-- Last reading or listening spot per item.
CREATE TABLE positions (
    item_id    INTEGER PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,
    locator    TEXT NOT NULL,                   -- EPUB CFI, PDF page, comic page or audio seconds
    percent    REAL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE paired_bookmarks (
    id            INTEGER PRIMARY KEY,
    link_id       INTEGER NOT NULL REFERENCES media_links(id) ON DELETE CASCADE,
    audio_seconds REAL NOT NULL,
    audio_chapter TEXT,
    ebook_locator TEXT NOT NULL,
    ebook_label   TEXT,
    name          TEXT,
    kind          TEXT NOT NULL CHECK (kind IN ('auto', 'manual')),
    created_at    INTEGER NOT NULL
);

CREATE TABLE duplicate_sets (
    id     INTEGER PRIMARY KEY,
    kind   TEXT NOT NULL CHECK (kind IN ('exact', 'likely')),
    status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'ignored'))
);

CREATE TABLE duplicate_members (
    set_id   INTEGER NOT NULL REFERENCES duplicate_sets(id) ON DELETE CASCADE,
    file_id  INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    decision TEXT CHECK (decision IN ('keep', 'delete', 'other_format')),
    PRIMARY KEY (set_id, file_id)
);

-- Fields Subbu changed by hand, so scans never overwrite them.
CREATE TABLE edited_fields (
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    field   TEXT NOT NULL,
    PRIMARY KEY (item_id, field)
);

CREATE TABLE reader_settings (
    scope       TEXT PRIMARY KEY,               -- 'global' or an item id
    font        TEXT,
    size        REAL,
    line_height REAL,
    margin      REAL,
    theme       TEXT,
    layout      TEXT
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Search index. Trigram tokenizer gives substring matching for any script,
-- including Tamil, as you type. rowid = items.id.
CREATE VIRTUAL TABLE items_fts USING fts5 (
    title, authors, series, tags, filename,
    tokenize = 'trigram'
);

-- Starter categories (spec: Library grid, rule 4).
INSERT INTO categories (name, kind, sort_order) VALUES
    ('Fiction', 'category', 1),
    ('Non-fiction', 'category', 2),
    ('Tamil', 'category', 3),
    ('Children', 'category', 4),
    ('Comics', 'category', 5),
    ('Magazines', 'category', 6),
    ('Audiobooks', 'category', 7),
    ('Biography', 'category', 8),
    ('History', 'category', 9),
    ('Science', 'category', 10),
    ('Self-help', 'category', 11),
    ('Religion and spirituality', 'category', 12),
    ('Reference', 'category', 13);

INSERT INTO settings (key, value) VALUES
    ('theme', 'system'),
    ('ui_font', 'Inter'),
    ('ui_text_size', 'medium'),
    ('grid_density', 'comfortable');
