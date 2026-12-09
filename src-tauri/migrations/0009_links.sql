-- v9: unlinking keeps a link's paired bookmarks but stops opening both together.
ALTER TABLE media_links ADD COLUMN active INTEGER NOT NULL DEFAULT 1;
CREATE INDEX media_links_audio ON media_links(audio_item_id);
CREATE INDEX paired_bookmarks_link ON paired_bookmarks(link_id, created_at);
