CREATE TABLE schools
(
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL,
    city    TEXT,
    address TEXT
);

CREATE TABLE classes
(
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL,
    school_id    INTEGER NOT NULL REFERENCES schools (id) ON DELETE RESTRICT,
    treasurer_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    access_code  TEXT    NOT NULL UNIQUE,
    blocked      INTEGER NOT NULL DEFAULT 0,
    created_at   INTEGER NOT NULL
);

CREATE INDEX idx_classes_treasurer ON classes (treasurer_id);
CREATE INDEX idx_classes_school ON classes (school_id);

-- Linki zapraszające do rejestracji w danej klasie.
CREATE TABLE class_invites
(
    id         INTEGER PRIMARY KEY,
    class_id   INTEGER NOT NULL REFERENCES classes (id) ON DELETE CASCADE,
    created_by INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token      TEXT    NOT NULL UNIQUE,
    email      TEXT,
    used_by    INTEGER REFERENCES users (id) ON DELETE SET NULL,
    expires_at INTEGER,
    created_at INTEGER NOT NULL
);

CREATE INDEX idx_class_invites_class ON class_invites (class_id);

-- Klasa, do której przypisane jest dziecko (NULL dla dorosłych).
ALTER TABLE users
    ADD COLUMN class_id INTEGER REFERENCES classes (id) ON DELETE SET NULL;

CREATE INDEX idx_users_class ON users (class_id);
