-- Existing accounts retain NULL until an explicit identity backfill.
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS principal_id TEXT;
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS mailbox_resource_id TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS accounts_principal_id_key ON accounts (principal_id);
CREATE UNIQUE INDEX IF NOT EXISTS accounts_mailbox_resource_id_key ON accounts (mailbox_resource_id);
