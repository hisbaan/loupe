-- Your notes on a pull request are numbered 1, 2, 3... in the order you wrote
-- them, so you and your agent can talk about "note 3" rather than a row id
-- that counts everyone's notes. The agent sees and resolves notes by number.
-- A number is never given out twice, even after its note is deleted, so an
-- agent holding an old number can't resolve a note it never read:
-- agent_note_numbers keeps the last number given out on each pull request.
CREATE TABLE agent_note_numbers (
    user_id     INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    repo_id     INTEGER NOT NULL,
    pr_number   INTEGER NOT NULL,
    last_number INTEGER NOT NULL,
    PRIMARY KEY (user_id, repo_id, pr_number)
);

-- Always set on insert (from agent_note_numbers); SQLite can't add a NOT NULL
-- column without a default.
ALTER TABLE agent_notes ADD COLUMN number INTEGER;

UPDATE agent_notes SET number = (
    SELECT n FROM (
        SELECT id, row_number() OVER (PARTITION BY user_id, repo_id, pr_number ORDER BY created_at, id) AS n
        FROM agent_notes
    ) numbered
    WHERE numbered.id = agent_notes.id
);

INSERT INTO agent_note_numbers (user_id, repo_id, pr_number, last_number)
SELECT user_id, repo_id, pr_number, max(number) FROM agent_notes GROUP BY user_id, repo_id, pr_number;

CREATE UNIQUE INDEX agent_notes_number ON agent_notes(user_id, repo_id, pr_number, number);
