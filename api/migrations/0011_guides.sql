-- What the model writes is a guide that helps a person review a pull request,
-- not a review: "review" is what the person does, and submits to GitHub.
ALTER TABLE reviews RENAME TO guides;
ALTER TABLE guides RENAME COLUMN review_json TO guide_json;
DROP INDEX reviews_lookup;
CREATE INDEX guides_lookup ON guides(repo_id, pr_number, head_sha);

-- Schema 3 renames the attention level review_closely to read_closely. Inside
-- a JSON string a quote is escaped, so this exact key and value only match a
-- section's attention, never text the model wrote.
UPDATE guides
SET guide_json = json_set(
        replace(guide_json, '"attention":"review_closely"', '"attention":"read_closely"'),
        '$.schema_version', 3),
    schema_version = 3
WHERE schema_version = 2;
