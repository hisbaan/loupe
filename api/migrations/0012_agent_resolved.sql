-- Your coding agent can resolve the notes it addressed (resolve_notes over
-- MCP). resolved_by says who resolved a note; resolution is what the agent said
-- it did. Notes resolved until now were resolved by their author.
ALTER TABLE agent_notes ADD COLUMN resolved_by TEXT CHECK (resolved_by IN ('user', 'agent'));
ALTER TABLE agent_notes ADD COLUMN resolution TEXT;
UPDATE agent_notes SET resolved_by = 'user' WHERE resolved = 1;
