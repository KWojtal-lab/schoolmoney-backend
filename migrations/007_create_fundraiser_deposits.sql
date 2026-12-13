-- Historia zasileń (wpłat Skarbnika/autora) na konto zbiórki.
-- W odróżnieniu od fundraiser_payments (wpłaty rodziców za dzieci)
-- i fundraiser_withdrawals (wypłaty ze zbiórki).
CREATE TABLE fundraiser_deposits
(
    id            INTEGER PRIMARY KEY,
    fundraiser_id INTEGER NOT NULL REFERENCES fundraisers (id) ON DELETE CASCADE,
    author_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    amount        INTEGER NOT NULL CHECK (amount > 0),
    title         TEXT    NOT NULL,
    transfer_id   INTEGER REFERENCES transfers (id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL
);

CREATE INDEX idx_fundraiser_deposits_fundraiser ON fundraiser_deposits (fundraiser_id);
