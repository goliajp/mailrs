CREATE TABLE IF NOT EXISTS label_id_counters (
    account_address TEXT PRIMARY KEY,
    last_id BIGINT NOT NULL
);

INSERT INTO label_id_counters (account_address, last_id)
SELECT account_address, MAX(id) FROM labels GROUP BY account_address
ON CONFLICT (account_address) DO UPDATE
SET last_id = GREATEST(label_id_counters.last_id, EXCLUDED.last_id);
