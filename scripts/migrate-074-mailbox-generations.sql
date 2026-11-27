CREATE TABLE IF NOT EXISTS mailbox_generations (
    user_address TEXT PRIMARY KEY,
    last_value BIGINT NOT NULL CHECK (last_value BETWEEN 1 AND 4294967295)
);

-- Existing rows keep the UIDVALIDITY clients already know. Negative SQL
-- integers represent values in the upper half of the unsigned IMAP range.
INSERT INTO mailbox_generations (user_address, last_value)
SELECT user_address, MAX(CASE WHEN uidvalidity < 0 THEN uidvalidity + 4294967296
                              ELSE GREATEST(uidvalidity, 1) END)
FROM mailboxes GROUP BY user_address
ON CONFLICT (user_address) DO UPDATE
SET last_value = GREATEST(mailbox_generations.last_value, EXCLUDED.last_value);
