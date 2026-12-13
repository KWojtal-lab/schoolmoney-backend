CREATE TABLE users
(
    id            INTEGER PRIMARY KEY,
    first_name    TEXT    NOT NULL,
    last_name     TEXT    NOT NULL,
    email         TEXT    NOT NULL UNIQUE,
    parent        INTEGER REFERENCES users (id),
    password_hash TEXT    NOT NULL,
    date_of_birth INTEGER NOT NULL,
    avatar        BLOB
);