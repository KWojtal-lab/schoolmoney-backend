use crate::finance::now;
use crate::structs::DBChatMessage;
use crate::{DatabaseConnection, DbError};

impl DatabaseConnection {
    
    pub async fn insert_chat_message(
        &self,
        class_id: Option<i64>,
        sender_id: i64,
        recipient_id: Option<i64>,
        body: &str,
    ) -> Result<DBChatMessage, DbError> {
        let id = sqlx::query(
            "
                INSERT INTO chat_messages (class_id, sender_id, recipient_id, body, created_at)
                VALUES (?, ?, ?, ?, ?)
            ",
        )
        .bind(class_id)
        .bind(sender_id)
        .bind(recipient_id)
        .bind(body)
        .bind(now())
        .execute(self.pool())
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        sqlx::query_as::<_, DBChatMessage>("SELECT * FROM chat_messages WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_class_messages(
        &self,
        class_id: i64,
        after_id: i64,
        limit: i64,
    ) -> Result<Vec<DBChatMessage>, DbError> {
        sqlx::query_as::<_, DBChatMessage>(
            "
                SELECT * FROM chat_messages
                WHERE class_id = ? AND recipient_id IS NULL AND id > ?
                ORDER BY id
                LIMIT ?
            ",
        )
        .bind(class_id)
        .bind(after_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_direct_messages(
        &self,
        user_a: i64,
        user_b: i64,
        after_id: i64,
        limit: i64,
    ) -> Result<Vec<DBChatMessage>, DbError> {
        sqlx::query_as::<_, DBChatMessage>(
            "
                SELECT * FROM chat_messages
                WHERE class_id IS NULL
                  AND ((sender_id = ? AND recipient_id = ?) OR (sender_id = ? AND recipient_id = ?))
                  AND id > ?
                ORDER BY id
                LIMIT ?
            ",
        )
        .bind(user_a)
        .bind(user_b)
        .bind(user_b)
        .bind(user_a)
        .bind(after_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn mark_direct_messages_read(
        &self,
        user_id: i64,
        other_user_id: Option<i64>,
    ) -> Result<(), DbError> {
        match other_user_id {
            Some(other) => {
                sqlx::query(
                    "
                        UPDATE chat_messages SET read_at = ?
                        WHERE recipient_id = ? AND sender_id = ? AND read_at IS NULL
                    ",
                )
                .bind(now())
                .bind(user_id)
                .bind(other)
                .execute(self.pool())
                .await
            }
            None => {
                sqlx::query(
                    "
                        UPDATE chat_messages SET read_at = ?
                        WHERE recipient_id = ? AND read_at IS NULL
                    ",
                )
                .bind(now())
                .bind(user_id)
                .execute(self.pool())
                .await
            }
        }
        .map(|_| ())
        .map_err(DbError::from_sqlx)
    }
}
