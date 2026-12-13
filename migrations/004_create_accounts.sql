-- Wirtualne konta bankowe w systemie.
-- kind: personal   - główne konto rodzica,
--       collection - konto konkretnej zbiórki,
--       external   - rachunek poza systemem (wpłaty/wypłaty zewnętrzne).
CREATE TABLE accounts
(
    id         INTEGER PRIMARY KEY,
    iban       TEXT    NOT NULL UNIQUE,
    owner_id   INTEGER REFERENCES users (id) ON DELETE CASCADE,
    kind       TEXT    NOT NULL,
    label      TEXT    NOT NULL,
    balance    INTEGER NOT NULL DEFAULT 0,
    blocked    INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE UNIQUE INDEX idx_accounts_owner_personal ON accounts (owner_id) WHERE kind = 'personal';
CREATE INDEX idx_accounts_kind ON accounts (kind);

-- Pojedynczy przelew między kontami. Brak konta docelowego oznacza wypłatę poza system.
CREATE TABLE transfers
(
    id              INTEGER PRIMARY KEY,
    from_account_id INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    to_account_id   INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    amount          INTEGER NOT NULL CHECK (amount > 0),
    title           TEXT    NOT NULL,
    created_at      INTEGER NOT NULL
);

CREATE INDEX idx_transfers_from ON transfers (from_account_id);
CREATE INDEX idx_transfers_to ON transfers (to_account_id);
CREATE INDEX idx_transfers_created ON transfers (created_at);
