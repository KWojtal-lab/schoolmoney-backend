-- Czat klasowy (recipient_id NULL) oraz wiadomości prywatne (rodzic - rodzic).
CREATE TABLE chat_messages
(
    id           INTEGER PRIMARY KEY,
    class_id     INTEGER REFERENCES classes (id) ON DELETE CASCADE,
    sender_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    recipient_id INTEGER REFERENCES users (id) ON DELETE CASCADE,
    body         TEXT    NOT NULL,
    created_at   INTEGER NOT NULL,
    read_at      INTEGER
);

CREATE INDEX idx_chat_class ON chat_messages (class_id, created_at);
CREATE INDEX idx_chat_direct ON chat_messages (sender_id, recipient_id, created_at);
