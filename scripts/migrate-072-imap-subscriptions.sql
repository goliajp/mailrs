CREATE TABLE IF NOT EXISTS imap_unsubscribed (
    account_address TEXT NOT NULL,
    folder TEXT NOT NULL,
    PRIMARY KEY (account_address, folder)
);
