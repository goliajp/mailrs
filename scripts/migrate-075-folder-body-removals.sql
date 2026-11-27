-- Committed with the folder deletion. Restarting the core retries disk cleanup.
CREATE TABLE IF NOT EXISTS folder_body_removals (
    user_address TEXT NOT NULL REFERENCES accounts(address) ON DELETE CASCADE,
    maildir_id TEXT NOT NULL,
    PRIMARY KEY (user_address, maildir_id)
);
