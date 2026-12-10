-- Agent notes can answer a guide as well as point at lines: a note on the
-- guide's overview, one of its questions or a section's overview. Such a note
-- keeps the text it answers (quote), copied from the guide when it's written,
-- so it still reads right once that guide is old or gone; guide_id is only to
-- show it beside the guide. guide_target is 'summary', 'question:<n>' or
-- 'section:<n>' (0-based). A note is either on lines or on a guide, never both.
--
-- SQLite can't drop NOT NULL from a column, so the table is rebuilt.
CREATE TABLE agent_notes_new (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    repo_id         INTEGER NOT NULL,
    pr_number       INTEGER NOT NULL,
    path            TEXT,
    side            TEXT    CHECK (side IN ('new', 'old')),
    start_line      INTEGER,
    end_line        INTEGER,
    head_sha        TEXT    NOT NULL,
    hunk_id         TEXT,
    snippet         TEXT,
    body            TEXT    NOT NULL,
    finding_key     TEXT,
    resolved        INTEGER NOT NULL DEFAULT 0,
    handed_off_sha  TEXT,
    handed_off_at   INTEGER,
    created_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    updated_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    guide_id        INTEGER REFERENCES guides(id) ON DELETE SET NULL,
    guide_target    TEXT,
    quote           TEXT,
    resolved_by     TEXT    CHECK (resolved_by IN ('user', 'agent')),
    resolution      TEXT,
    CHECK (
        (guide_target IS NULL AND quote IS NULL AND guide_id IS NULL
            AND path IS NOT NULL AND side IS NOT NULL AND start_line IS NOT NULL AND end_line IS NOT NULL)
        OR (guide_target IS NOT NULL AND quote IS NOT NULL
            AND path IS NULL AND side IS NULL AND start_line IS NULL AND end_line IS NULL
            AND hunk_id IS NULL AND snippet IS NULL AND finding_key IS NULL)
    ),
    CHECK (resolved = 1 OR (resolved_by IS NULL AND resolution IS NULL))
);

INSERT INTO agent_notes_new (id, user_id, repo_id, pr_number, path, side, start_line, end_line, head_sha, hunk_id,
                             snippet, body, finding_key, resolved, handed_off_sha, handed_off_at, created_at,
                             updated_at, resolved_by, resolution)
SELECT id, user_id, repo_id, pr_number, path, side, start_line, end_line, head_sha, hunk_id,
       snippet, body, finding_key, resolved, handed_off_sha, handed_off_at, created_at,
       updated_at, resolved_by, CASE WHEN resolved = 1 THEN resolution END
FROM agent_notes;

DROP TABLE agent_notes;
ALTER TABLE agent_notes_new RENAME TO agent_notes;
CREATE INDEX agent_notes_lookup ON agent_notes(user_id, repo_id, pr_number);
