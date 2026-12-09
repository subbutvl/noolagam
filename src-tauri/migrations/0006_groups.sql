-- v6: group suggestions remember what they matched. Any change Subbu makes
-- to a group turns it manual, and scans never touch manual groups.

-- The normalised series or magazine name a suggestion was built from, so a
-- rescan finds the same group (and a rejected one stays rejected).
ALTER TABLE groups ADD COLUMN match_key TEXT;
-- high: from the books' own series metadata; medium: guessed from titles.
ALTER TABLE groups ADD COLUMN confidence TEXT NOT NULL DEFAULT 'high';
ALTER TABLE groups ADD COLUMN created_at INTEGER NOT NULL DEFAULT 0;
CREATE INDEX groups_key ON groups(match_key);
CREATE INDEX group_members_item ON group_members(item_id);

