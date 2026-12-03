-- Tokens a user gives their coding agent so it can review pull requests through
-- Loupe's MCP endpoint. Only a hash is stored; the token is shown once. A token
-- acts as its user only on the MCP endpoint, never on the rest of the API.
CREATE TABLE agent_tokens (
    id              INTEGER PRIMARY KEY,
    user_id         INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name            TEXT    NOT NULL,
    token_hash      BLOB    NOT NULL UNIQUE,
    created_at      INTEGER NOT NULL DEFAULT (unixepoch()),
    last_used_at    INTEGER
);

CREATE INDEX agent_tokens_user ON agent_tokens(user_id);

-- Where a review came from: 'loupe' ran the model itself; 'agent' is JSON the
-- user's own coding agent submitted, so its prompt, model and content are only
-- as trustworthy as the person who submitted it. Agent reviews start private
-- (shared = 0) and are only ever shown to people who trust their submitter.
ALTER TABLE reviews ADD COLUMN source TEXT NOT NULL DEFAULT 'loupe' CHECK (source IN ('loupe', 'agent'));
ALTER TABLE reviews ADD COLUMN shared INTEGER NOT NULL DEFAULT 1;
