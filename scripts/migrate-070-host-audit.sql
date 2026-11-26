-- A host grant commits with its audit record. Keep its shared-log payload
-- until the host tool has confirmed it reached the administrator's audit view.
CREATE TABLE IF NOT EXISTS pending_host_audit (
    address TEXT PRIMARY KEY,
    payload TEXT NOT NULL
);
