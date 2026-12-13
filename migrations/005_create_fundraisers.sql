CREATE TABLE fundraisers
(
    id               INTEGER PRIMARY KEY,
    class_id         INTEGER NOT NULL REFERENCES classes (id) ON DELETE CASCADE,
    author_id        INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    account_id       INTEGER NOT NULL UNIQUE REFERENCES accounts (id),
    title            TEXT    NOT NULL,
    goal             TEXT    NOT NULL,
    description      TEXT,
    logo             BLOB,
    amount_per_child INTEGER NOT NULL CHECK (amount_per_child > 0),
    starts_at        INTEGER NOT NULL,
    ends_at          INTEGER NOT NULL,
    status           TEXT    NOT NULL DEFAULT 'active',
    blocked          INTEGER NOT NULL DEFAULT 0,
    created_at       INTEGER NOT NULL
);

CREATE INDEX idx_fundraisers_class ON fundraisers (class_id);
CREATE INDEX idx_fundraisers_author ON fundraisers (author_id);

-- Wpłaty rodziców. Płatność jest "binarna": każdemu dziecku przypisana jest
-- kwota amount_per_child, płatności mogą być jednak dokonywane w częściach.
CREATE TABLE fundraiser_payments
(
    id            INTEGER PRIMARY KEY,
    fundraiser_id INTEGER NOT NULL REFERENCES fundraisers (id) ON DELETE CASCADE,
    child_id      INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    payer_id      INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    amount        INTEGER NOT NULL CHECK (amount > 0),
    refunded      INTEGER NOT NULL DEFAULT 0,
    transfer_id   INTEGER REFERENCES transfers (id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL
);

CREATE INDEX idx_fundraiser_payments_fundraiser ON fundraiser_payments (fundraiser_id);
CREATE INDEX idx_fundraiser_payments_child ON fundraiser_payments (child_id);

-- Faktury/rachunki za zakupy w ramach zbiórki, widoczne dla wszystkich.
CREATE TABLE fundraiser_invoices
(
    id            INTEGER PRIMARY KEY,
    fundraiser_id INTEGER NOT NULL REFERENCES fundraisers (id) ON DELETE CASCADE,
    uploaded_by   INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    title         TEXT    NOT NULL,
    amount        INTEGER NOT NULL CHECK (amount >= 0),
    file_name     TEXT,
    file          BLOB,
    created_at    INTEGER NOT NULL
);

CREATE INDEX idx_fundraiser_invoices_fundraiser ON fundraiser_invoices (fundraiser_id);

-- Wypłaty środków ze zbiórki na konto (rodzica lub zewnętrzne).
CREATE TABLE fundraiser_withdrawals
(
    id            INTEGER PRIMARY KEY,
    fundraiser_id INTEGER NOT NULL REFERENCES fundraisers (id) ON DELETE CASCADE,
    author_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    to_account_id INTEGER NOT NULL REFERENCES accounts (id),
    amount        INTEGER NOT NULL CHECK (amount > 0),
    title         TEXT    NOT NULL,
    transfer_id   INTEGER REFERENCES transfers (id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL
);

CREATE INDEX idx_fundraiser_withdrawals_fundraiser ON fundraiser_withdrawals (fundraiser_id);
