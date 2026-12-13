use crate::structs::{DBClass, DBClassInvite, DBSchool};
use crate::users::rand_token;
use crate::{DatabaseConnection, DbError, class_status, role};

impl DatabaseConnection {
    
    pub async fn find_or_create_school(
        &self,
        name: &str,
        city: Option<&str>,
        address: Option<&str>,
    ) -> Result<i64, DbError> {
        if let Some(school) = sqlx::query_as::<_, DBSchool>(
            "SELECT * FROM schools WHERE name = ? AND COALESCE(city, '') = COALESCE(?, '')",
        )
        .bind(name)
        .bind(city)
        .fetch_optional(self.pool())
        .await
        .map_err(DbError::from_sqlx)?
        {
            return Ok(school.id);
        }

        sqlx::query("INSERT INTO schools (name, city, address) VALUES (?, ?, ?)")
            .bind(name)
            .bind(city)
            .bind(address)
            .execute(self.pool())
            .await
            .map(|result| result.last_insert_rowid())
            .map_err(DbError::from_sqlx)
    }

    pub async fn get_school(&self, id: i64) -> Result<DBSchool, DbError> {
        sqlx::query_as::<_, DBSchool>("SELECT * FROM schools WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn create_class(
        &self,
        name: &str,
        school_id: i64,
        treasurer_id: i64,
    ) -> Result<DBClass, DbError> {
        let access_code = self.generate_access_code().await?;

        let id = sqlx::query(
            "
                INSERT INTO classes (name, school_id, treasurer_id, access_code, created_at)
                VALUES (?, ?, ?, ?, ?)
            ",
        )
        .bind(name)
        .bind(school_id)
        .bind(treasurer_id)
        .bind(&access_code)
        .bind(crate::finance::now())
        .execute(self.pool())
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        
        sqlx::query("UPDATE users SET role = ? WHERE id = ? AND role = 'parent'")
            .bind(role::TREASURER)
            .bind(treasurer_id)
            .execute(self.pool())
            .await
            .map_err(DbError::from_sqlx)?;

        self.get_class(id).await
    }

    pub async fn get_class(&self, id: i64) -> Result<DBClass, DbError> {
        sqlx::query_as::<_, DBClass>("SELECT * FROM classes WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_classes_for_user(&self, user_id: i64) -> Result<Vec<DBClass>, DbError> {
        sqlx::query_as::<_, DBClass>(
            "
                SELECT * FROM classes
                WHERE treasurer_id = ?
                   OR id IN (
                       SELECT class_id FROM users
                       WHERE parent = ? AND class_id IS NOT NULL AND class_status = 'active'
                   )
                ORDER BY created_at DESC
            ",
        )
        .bind(user_id)
        .bind(user_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    pub async fn list_all_classes(&self) -> Result<Vec<DBClass>, DbError> {
        sqlx::query_as::<_, DBClass>("SELECT * FROM classes ORDER BY id")
            .fetch_all(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn update_class_name(&self, id: i64, name: &str) -> Result<(), DbError> {
        sqlx::query("UPDATE classes SET name = ? WHERE id = ?")
            .bind(name)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn set_class_blocked(&self, id: i64, blocked: bool) -> Result<(), DbError> {
        sqlx::query("UPDATE classes SET blocked = ? WHERE id = ?")
            .bind(blocked)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn delete_class(&self, id: i64) -> Result<(), DbError> {
        sqlx::query("DELETE FROM classes WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn generate_access_code(&self) -> Result<String, DbError> {
        for _ in 0..10 {
            let code = rand_token(6);
            let exists =
                sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM classes WHERE access_code = ?")
                    .bind(&code)
                    .fetch_one(self.pool())
                    .await
                    .map_err(DbError::from_sqlx)?;

            if exists == 0 {
                return Ok(code);
            }
        }
        Err(DbError::NotUnique)
    }

    pub async fn regenerate_access_code(&self, class_id: i64) -> Result<String, DbError> {
        let code = self.generate_access_code().await?;
        sqlx::query("UPDATE classes SET access_code = ? WHERE id = ?")
            .bind(&code)
            .bind(class_id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)?;
        Ok(code)
    }

    
    pub async fn resolve_class_code(&self, code: &str) -> Result<i64, DbError> {
        let code = code.trim().to_ascii_uppercase();

        if let Some(class_id) =
            sqlx::query_scalar::<_, i64>("SELECT id FROM classes WHERE access_code = ?")
                .bind(&code)
                .fetch_optional(self.pool())
                .await
                .map_err(DbError::from_sqlx)?
        {
            return Ok(class_id);
        }

        let invite =
            sqlx::query_as::<_, DBClassInvite>("SELECT * FROM class_invites WHERE token = ?")
                .bind(&code)
                .fetch_optional(self.pool())
                .await
                .map_err(DbError::from_sqlx)?
                .ok_or(DbError::NotFound)?;

        if invite
            .expires_at
            .is_some_and(|expires| expires < crate::finance::now())
        {
            return Err(DbError::NotFound);
        }

        Ok(invite.class_id)
    }

    
    pub async fn create_invite(
        &self,
        class_id: i64,
        created_by: i64,
        email: Option<&str>,
        expires_at: Option<i64>,
    ) -> Result<DBClassInvite, DbError> {
        let token = rand_token(24);
        let id = sqlx::query(
            "
                INSERT INTO class_invites (class_id, created_by, token, email, expires_at, created_at)
                VALUES (?, ?, ?, ?, ?, ?)
            ",
        )
        .bind(class_id)
        .bind(created_by)
        .bind(&token)
        .bind(email.map(str::to_ascii_lowercase))
        .bind(expires_at)
        .bind(crate::finance::now())
        .execute(self.pool())
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        sqlx::query_as::<_, DBClassInvite>("SELECT * FROM class_invites WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn list_invites(&self, class_id: i64) -> Result<Vec<DBClassInvite>, DbError> {
        sqlx::query_as::<_, DBClassInvite>(
            "SELECT * FROM class_invites WHERE class_id = ? ORDER BY created_at DESC",
        )
        .bind(class_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    pub async fn delete_invite(&self, class_id: i64, invite_id: i64) -> Result<(), DbError> {
        sqlx::query("DELETE FROM class_invites WHERE id = ? AND class_id = ?")
            .bind(invite_id)
            .bind(class_id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn mark_invite_used(&self, token: &str, user_id: i64) -> Result<(), DbError> {
        sqlx::query("UPDATE class_invites SET used_by = ? WHERE token = ?")
            .bind(user_id)
            .bind(token)
            .execute(self.pool())
            .await
            .map(|_| ())
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn approve_child(&self, class_id: i64, child_id: i64) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE users SET class_status = ? WHERE id = ? AND class_id = ? AND class_status = ?",
        )
        .bind(class_status::ACTIVE)
        .bind(child_id)
        .bind(class_id)
        .bind(class_status::PENDING)
        .execute(self.pool())
        .await
        .and_then(check_affected)
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn is_treasurer_of(&self, class_id: i64, user_id: i64) -> Result<bool, DbError> {
        let count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM classes WHERE id = ? AND treasurer_id = ?",
        )
        .bind(class_id)
        .bind(user_id)
        .fetch_one(self.pool())
        .await
        .map_err(DbError::from_sqlx)?;
        Ok(count > 0)
    }

    
    pub async fn is_class_member(&self, class_id: i64, user_id: i64) -> Result<bool, DbError> {
        let count = sqlx::query_scalar::<_, i64>(
            "
                SELECT COUNT(*) FROM classes WHERE id = ? AND treasurer_id = ?
                UNION ALL
                SELECT COUNT(*) FROM users
                WHERE class_id = ? AND parent = ? AND class_status = 'active'
            ",
        )
        .bind(class_id)
        .bind(user_id)
        .bind(class_id)
        .bind(user_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)?
        .into_iter()
        .sum::<i64>();
        Ok(count > 0)
    }
}

fn check_affected(result: sqlx::sqlite::SqliteQueryResult) -> Result<(), sqlx::Error> {
    if result.rows_affected() == 0 {
        Err(sqlx::Error::RowNotFound)
    } else {
        Ok(())
    }
}
