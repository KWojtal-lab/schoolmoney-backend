use crate::structs::DBUser;
use crate::{DatabaseConnection, DbError, role};
use argon2::{Algorithm, Argon2, Params, PasswordHasher, Version};
use std::sync::LazyLock;

static ARGON: LazyLock<Argon2> =
    LazyLock::new(|| Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::default()));

pub fn hash_password(password: &str) -> String {
    ARGON
        .hash_password(password.as_bytes())
        .expect("argon2 accepts any password length")
        .to_string()
}

impl DBUser {
    
    #[allow(clippy::too_many_arguments)]
    pub async fn insert_new(
        first_name: impl Into<String>,
        last_name: impl Into<String>,
        email: impl Into<String>,
        date_of_birth: i64,
        password: &str,
        user_role: &str,
        connection: &DatabaseConnection,
    ) -> Result<DBUser, DbError> {
        let email = email.into().to_ascii_lowercase();
        let password_hash = hash_password(password);

        let id = connection
            .insert_user(
                &first_name.into(),
                &last_name.into(),
                Some(&email),
                &password_hash,
                date_of_birth,
                user_role,
                None,
            )
            .await?;

        connection.create_personal_account(id).await?;

        connection.get_user(id).await
    }

    
    pub async fn insert_child(
        parent_id: i64,
        first_name: impl Into<String>,
        last_name: impl Into<String>,
        date_of_birth: i64,
        connection: &DatabaseConnection,
    ) -> Result<DBUser, DbError> {
        
        let password_hash = hash_password(&format!("child-{}-{}", parent_id, rand_token(24)));

        let id = connection
            .insert_user(
                &first_name.into(),
                &last_name.into(),
                None,
                &password_hash,
                date_of_birth,
                role::CHILD,
                Some(parent_id),
            )
            .await?;

        connection.get_user(id).await
    }
}

impl DatabaseConnection {
    
    #[allow(clippy::too_many_arguments)]
    pub async fn insert_user(
        &self,
        first_name: &str,
        last_name: &str,
        email: Option<&str>,
        password_hash: &str,
        date_of_birth: i64,
        user_role: &str,
        parent: Option<i64>,
    ) -> Result<i64, DbError> {
        sqlx::query(
            "
                INSERT INTO users (first_name, last_name, email, password_hash, date_of_birth, role, parent)
                VALUES (?, ?, ?, ?, ?, ?, ?)
            ",
        )
        .bind(first_name)
        .bind(last_name)
        .bind(email)
        .bind(password_hash)
        .bind(date_of_birth)
        .bind(user_role)
        .bind(parent)
        .execute(self.pool())
        .await
        .map(|result| result.last_insert_rowid())
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn delete_user(&self, id: i64) -> Result<(), DbError> {
        sqlx::query("DELETE FROM users WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(|result| {
                if result.rows_affected() == 0 {
                    Err(sqlx::Error::RowNotFound)
                } else {
                    Ok(())
                }
            })
            .map_err(DbError::from_sqlx)
    }

    pub async fn get_user(&self, id: i64) -> Result<DBUser, DbError> {
        sqlx::query_as::<_, DBUser>("SELECT * FROM users WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn get_user_by_email(&self, email: &str) -> Result<DBUser, DbError> {
        sqlx::query_as::<_, DBUser>("SELECT * FROM users WHERE email = ?")
            .bind(email.to_ascii_lowercase())
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn update_user_profile(
        &self,
        id: i64,
        first_name: &str,
        last_name: &str,
        date_of_birth: i64,
        email: Option<&str>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "
                UPDATE users
                SET first_name = ?, last_name = ?, date_of_birth = ?, email = COALESCE(?, email)
                WHERE id = ?
            ",
        )
        .bind(first_name)
        .bind(last_name)
        .bind(date_of_birth)
        .bind(email)
        .bind(id)
        .execute(self.pool())
        .await
        .and_then(check_affected)
        .map_err(DbError::from_sqlx)
    }

    pub async fn update_user_avatar(&self, id: i64, avatar: Option<&[u8]>) -> Result<(), DbError> {
        sqlx::query("UPDATE users SET avatar = ? WHERE id = ?")
            .bind(avatar)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn update_user_password(&self, id: i64, password: &str) -> Result<(), DbError> {
        let password_hash = hash_password(password);
        sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
            .bind(password_hash)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn set_user_blocked(&self, id: i64, blocked: bool) -> Result<(), DbError> {
        sqlx::query("UPDATE users SET blocked = ? WHERE id = ?")
            .bind(blocked)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn set_user_role(&self, id: i64, user_role: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE users SET role = ? WHERE id = ?")
            .bind(user_role)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_children(&self, parent_id: i64) -> Result<Vec<DBUser>, DbError> {
        sqlx::query_as::<_, DBUser>("SELECT * FROM users WHERE parent = ? ORDER BY first_name")
            .bind(parent_id)
            .fetch_all(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_class_children(
        &self,
        class_id: i64,
        only_active: bool,
    ) -> Result<Vec<DBUser>, DbError> {
        let sql = if only_active {
            "SELECT * FROM users WHERE class_id = ? AND class_status = 'active' ORDER BY last_name, first_name"
        } else {
            "SELECT * FROM users WHERE class_id = ? ORDER BY class_status, last_name, first_name"
        };

        sqlx::query_as::<_, DBUser>(sql)
            .bind(class_id)
            .fetch_all(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn assign_child_to_class(
        &self,
        child_id: i64,
        class_id: i64,
        status: &str,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE users SET class_id = ?, class_status = ? WHERE id = ? AND role = 'child'",
        )
        .bind(class_id)
        .bind(status)
        .bind(child_id)
        .execute(self.pool())
        .await
        .and_then(check_affected)
        .map_err(DbError::from_sqlx)
    }

    pub async fn set_class_status(&self, child_id: i64, status: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE users SET class_status = ? WHERE id = ?")
            .bind(status)
            .bind(child_id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn detach_child_from_class(&self, child_id: i64) -> Result<(), DbError> {
        sqlx::query("UPDATE users SET class_id = NULL, class_status = NULL WHERE id = ?")
            .bind(child_id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn search_parents(&self, query: &str, limit: i64) -> Result<Vec<DBUser>, DbError> {
        let pattern = format!("%{}%", query.to_ascii_lowercase());
        sqlx::query_as::<_, DBUser>(
            "
                SELECT * FROM users
                WHERE role IN ('parent', 'treasurer') AND email LIKE ?
                ORDER BY email
                LIMIT ?
            ",
        )
        .bind(pattern)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_users(
        &self,
        role_filter: Option<&str>,
        query: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<DBUser>, DbError> {
        let pattern = format!("%{}%", query.unwrap_or_default().to_ascii_lowercase());
        sqlx::query_as::<_, DBUser>(
            "
                SELECT * FROM users
                WHERE (?1 IS NULL OR role = ?1)
                  AND (first_name LIKE ?2 OR last_name LIKE ?2 OR email LIKE ?2)
                ORDER BY id
                LIMIT ?3 OFFSET ?4
            ",
        )
        .bind(role_filter)
        .bind(pattern)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_all_children(&self) -> Result<Vec<DBUser>, DbError> {
        sqlx::query_as::<_, DBUser>(
            "SELECT * FROM users WHERE role = 'child' ORDER BY last_name, first_name",
        )
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }
}


fn check_affected(result: sqlx::sqlite::SqliteQueryResult) -> Result<(), sqlx::Error> {
    if result.rows_affected() == 0 {
        Err(sqlx::Error::RowNotFound)
    } else {
        Ok(())
    }
}


pub fn rand_token(length: usize) -> String {
    use rand::Rng;
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::rng();
    (0..length)
        .map(|_| CHARSET[rng.random_range(0..CHARSET.len())] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::hash_password;

    #[test]
    fn hashes_are_verifiable() {
        let hash = hash_password("tajne-haslo");
        assert!(hash.starts_with("$argon2id$"));
    }
}
