-- One resumable attachment text walk per installation. The checkpoint
-- and any work it queues are committed in the same transaction.
CREATE TABLE IF NOT EXISTS attachment_text_backlog (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    revision BIGINT NOT NULL,
    checkpoint TEXT NOT NULL
);
