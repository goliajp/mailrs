-- Keep the domain row for account, alias and group foreign keys when an
-- administrator removes the domain from the hosted directory.
ALTER TABLE domains ADD COLUMN IF NOT EXISTS is_hosted BOOLEAN NOT NULL DEFAULT true;
