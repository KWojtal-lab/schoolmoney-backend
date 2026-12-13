-- Przebudowa tabeli użytkowników:
--  * email może być pusty (dzieci nie posiadają adresu email),
--  * dodanie roli, blokady konta oraz statusu przypisania do klasy.
CREATE TABLE users_new
(
    id            INTEGER PRIMARY KEY,
    first_name    TEXT    NOT NULL,
    last_name     TEXT    NOT NULL,
    email         TEXT UNIQUE,
    parent        INTEGER REFERENCES users_new (id) ON DELETE CASCADE,
    password_hash TEXT    NOT NULL,
    date_of_birth INTEGER NOT NULL,
    avatar        BLOB,
    role          TEXT    NOT NULL DEFAULT 'parent',
    blocked       INTEGER NOT NULL DEFAULT 0,
    class_status  TEXT
);

INSERT INTO users_new (id, first_name, last_name, email, parent, password_hash, date_of_birth, avatar)
SELECT id, first_name, last_name, email, parent, password_hash, date_of_birth, avatar
FROM users;

DROP TABLE users;
ALTER TABLE users_new
    RENAME TO users;

CREATE INDEX idx_users_parent ON users (parent);
CREATE INDEX idx_users_role ON users (role);
