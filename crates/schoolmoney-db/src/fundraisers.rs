use crate::finance::{now, transfer_in_tx};
use crate::structs::{
    DBAccount, DBFundraiser, DBFundraiserDeposit, DBFundraiserInvoice, DBFundraiserPayment,
    DBFundraiserWithdrawal, DBUser,
};
use crate::{DatabaseConnection, DbError, Money, account_kind, class_status};


pub struct NewFundraiser<'a> {
    pub class_id: i64,
    pub author_id: i64,
    pub title: &'a str,
    pub goal: &'a str,
    pub description: Option<&'a str>,
    pub logo: Option<&'a [u8]>,
    pub amount_per_child: Money,
    pub starts_at: i64,
    pub ends_at: i64,
}

impl DatabaseConnection {
    
    pub async fn create_fundraiser(
        &self,
        data: NewFundraiser<'_>,
    ) -> Result<DBFundraiser, DbError> {
        if data.amount_per_child <= 0 {
            return Err(DbError::Conflict);
        }

        let account_id = self
            .create_collection_account(&format!("Zbiórka: {}", data.title))
            .await?;

        let id = sqlx::query(
            "
                INSERT INTO fundraisers
                    (class_id, author_id, account_id, title, goal, description, logo,
                     amount_per_child, starts_at, ends_at, created_at)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ",
        )
        .bind(data.class_id)
        .bind(data.author_id)
        .bind(account_id)
        .bind(data.title)
        .bind(data.goal)
        .bind(data.description)
        .bind(data.logo)
        .bind(data.amount_per_child)
        .bind(data.starts_at)
        .bind(data.ends_at)
        .bind(now())
        .execute(self.pool())
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        self.get_fundraiser(id).await
    }

    pub async fn get_fundraiser(&self, id: i64) -> Result<DBFundraiser, DbError> {
        sqlx::query_as::<_, DBFundraiser>("SELECT * FROM fundraisers WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn list_fundraisers_for_class(
        &self,
        class_id: i64,
    ) -> Result<Vec<DBFundraiser>, DbError> {
        sqlx::query_as::<_, DBFundraiser>(
            "SELECT * FROM fundraisers WHERE class_id = ? ORDER BY created_at DESC",
        )
        .bind(class_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_fundraisers_for_user(
        &self,
        user_id: i64,
    ) -> Result<Vec<DBFundraiser>, DbError> {
        sqlx::query_as::<_, DBFundraiser>(
            "
                SELECT * FROM fundraisers
                WHERE class_id IN (
                    SELECT id FROM classes WHERE treasurer_id = ?
                    UNION
                    SELECT class_id FROM users
                        WHERE parent = ? AND class_id IS NOT NULL AND class_status = 'active'
                    UNION
                    SELECT class_id FROM users WHERE id = ?
                )
                ORDER BY created_at DESC
            ",
        )
        .bind(user_id)
        .bind(user_id)
        .bind(user_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    pub async fn list_all_fundraisers(&self) -> Result<Vec<DBFundraiser>, DbError> {
        sqlx::query_as::<_, DBFundraiser>("SELECT * FROM fundraisers ORDER BY id")
            .fetch_all(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_fundraiser(
        &self,
        id: i64,
        title: &str,
        goal: &str,
        description: Option<&str>,
        amount_per_child: Money,
        starts_at: i64,
        ends_at: i64,
    ) -> Result<(), DbError> {
        if amount_per_child <= 0 || ends_at < starts_at {
            return Err(DbError::Conflict);
        }

        sqlx::query(
            "
                UPDATE fundraisers
                SET title = ?, goal = ?, description = ?, amount_per_child = ?, starts_at = ?, ends_at = ?
                WHERE id = ? AND status = 'active'
            ",
        )
        .bind(title)
        .bind(goal)
        .bind(description)
        .bind(amount_per_child)
        .bind(starts_at)
        .bind(ends_at)
        .bind(id)
        .execute(self.pool())
        .await
        .and_then(check_affected)
        .map_err(DbError::from_sqlx)
    }

    pub async fn update_fundraiser_logo(
        &self,
        id: i64,
        logo: Option<&[u8]>,
    ) -> Result<(), DbError> {
        sqlx::query("UPDATE fundraisers SET logo = ? WHERE id = ?")
            .bind(logo)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn set_fundraiser_blocked(&self, id: i64, blocked: bool) -> Result<(), DbError> {
        sqlx::query("UPDATE fundraisers SET blocked = ? WHERE id = ?")
            .bind(blocked)
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn delete_fundraiser(&self, id: i64) -> Result<(), DbError> {
        sqlx::query("DELETE FROM fundraisers WHERE id = ?")
            .bind(id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    pub async fn fundraiser_account(&self, fundraiser_id: i64) -> Result<DBAccount, DbError> {
        sqlx::query_as::<_, DBAccount>(
            "
                SELECT accounts.* FROM accounts
                JOIN fundraisers ON fundraisers.account_id = accounts.id
                WHERE fundraisers.id = ?
            ",
        )
        .bind(fundraiser_id)
        .fetch_one(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn fundraiser_author_of_account(
        &self,
        account_id: i64,
    ) -> Result<Option<i64>, DbError> {
        sqlx::query_scalar::<_, i64>("SELECT author_id FROM fundraisers WHERE account_id = ?")
            .bind(account_id)
            .fetch_optional(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn paid_for_child(
        &self,
        fundraiser_id: i64,
        child_id: i64,
    ) -> Result<Money, DbError> {
        sqlx::query_scalar::<_, i64>(
            "
                SELECT COALESCE(SUM(amount), 0) FROM fundraiser_payments
                WHERE fundraiser_id = ? AND child_id = ? AND refunded = 0
            ",
        )
        .bind(fundraiser_id)
        .bind(child_id)
        .fetch_one(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    
    pub async fn collected_for_child(
        &self,
        fundraiser_id: i64,
        child_id: i64,
    ) -> Result<Money, DbError> {
        sqlx::query_scalar::<_, i64>(
            "
                SELECT COALESCE(SUM(amount), 0) FROM fundraiser_payments
                WHERE fundraiser_id = ? AND child_id = ?
            ",
        )
        .bind(fundraiser_id)
        .bind(child_id)
        .fetch_one(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    
    pub async fn pay_fundraiser(
        &self,
        fundraiser_id: i64,
        child_id: i64,
        payer_id: i64,
        amount: Money,
    ) -> Result<DBFundraiserPayment, DbError> {
        if amount <= 0 {
            return Err(DbError::Conflict);
        }

        let mut tx = self.pool().begin().await.map_err(DbError::from_sqlx)?;

        
        let fundraiser =
            sqlx::query_as::<_, DBFundraiser>("SELECT * FROM fundraisers WHERE id = ?")
                .bind(fundraiser_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(DbError::from_sqlx)?;
        if !fundraiser.is_active() || fundraiser.blocked {
            return Err(DbError::Conflict);
        }

        let child = sqlx::query_as::<_, DBUser>("SELECT * FROM users WHERE id = ?")
            .bind(child_id)
            .fetch_one(&mut *tx)
            .await
            .map_err(DbError::from_sqlx)?;
        if child.class_id != Some(fundraiser.class_id)
            || child.class_status.as_deref() != Some(class_status::ACTIVE)
        {
            return Err(DbError::Conflict);
        }

        let paid = sqlx::query_scalar::<_, i64>(
            "
                SELECT COALESCE(SUM(amount), 0) FROM fundraiser_payments
                WHERE fundraiser_id = ? AND child_id = ? AND refunded = 0
            ",
        )
        .bind(fundraiser_id)
        .bind(child_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from_sqlx)?;

        if amount > fundraiser.amount_per_child - paid {
            return Err(DbError::Conflict);
        }

        let payer_account = sqlx::query_as::<_, DBAccount>(
            "SELECT * FROM accounts WHERE owner_id = ? AND kind = 'personal'",
        )
        .bind(payer_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from_sqlx)?;
        let collection = sqlx::query_as::<_, DBAccount>(
            "
                SELECT accounts.* FROM accounts
                JOIN fundraisers ON fundraisers.account_id = accounts.id
                WHERE fundraisers.id = ?
            ",
        )
        .bind(fundraiser_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from_sqlx)?;

        let transfer_id = transfer_in_tx(
            &mut tx,
            payer_account.id,
            collection.id,
            amount,
            &format!("Wpłata na zbiórkę: {}", fundraiser.title),
        )
        .await?;

        let payment_id = sqlx::query(
            "
                INSERT INTO fundraiser_payments
                    (fundraiser_id, child_id, payer_id, amount, transfer_id, created_at)
                VALUES (?, ?, ?, ?, ?, ?)
            ",
        )
        .bind(fundraiser_id)
        .bind(child_id)
        .bind(payer_id)
        .bind(amount)
        .bind(transfer_id)
        .bind(now())
        .execute(&mut *tx)
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        tx.commit().await.map_err(DbError::from_sqlx)?;

        sqlx::query_as::<_, DBFundraiserPayment>("SELECT * FROM fundraiser_payments WHERE id = ?")
            .bind(payment_id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn list_payments(
        &self,
        fundraiser_id: i64,
    ) -> Result<Vec<DBFundraiserPayment>, DbError> {
        sqlx::query_as::<_, DBFundraiserPayment>(
            "
                SELECT * FROM fundraiser_payments
                WHERE fundraiser_id = ?
                ORDER BY created_at DESC, id DESC
            ",
        )
        .bind(fundraiser_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_child_payments(
        &self,
        class_id: i64,
        child_id: i64,
    ) -> Result<Vec<DBFundraiserPayment>, DbError> {
        sqlx::query_as::<_, DBFundraiserPayment>(
            "
                SELECT p.* FROM fundraiser_payments p
                JOIN fundraisers f ON f.id = p.fundraiser_id
                WHERE p.child_id = ? AND f.class_id = ?
                ORDER BY p.created_at DESC
            ",
        )
        .bind(child_id)
        .bind(class_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    #[allow(clippy::too_many_arguments)]
    pub async fn add_invoice(
        &self,
        fundraiser_id: i64,
        uploaded_by: i64,
        title: &str,
        amount: Money,
        file_name: Option<&str>,
        file: Option<&[u8]>,
    ) -> Result<DBFundraiserInvoice, DbError> {
        let id = sqlx::query(
            "
                INSERT INTO fundraiser_invoices
                    (fundraiser_id, uploaded_by, title, amount, file_name, file, created_at)
                VALUES (?, ?, ?, ?, ?, ?, ?)
            ",
        )
        .bind(fundraiser_id)
        .bind(uploaded_by)
        .bind(title)
        .bind(amount)
        .bind(file_name)
        .bind(file)
        .bind(now())
        .execute(self.pool())
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        sqlx::query_as::<_, DBFundraiserInvoice>("SELECT * FROM fundraiser_invoices WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn list_invoices(
        &self,
        fundraiser_id: i64,
    ) -> Result<Vec<DBFundraiserInvoice>, DbError> {
        sqlx::query_as::<_, DBFundraiserInvoice>(
            "SELECT * FROM fundraiser_invoices WHERE fundraiser_id = ? ORDER BY created_at DESC",
        )
        .bind(fundraiser_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    pub async fn get_invoice(&self, id: i64) -> Result<DBFundraiserInvoice, DbError> {
        sqlx::query_as::<_, DBFundraiserInvoice>("SELECT * FROM fundraiser_invoices WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn delete_invoice(&self, fundraiser_id: i64, invoice_id: i64) -> Result<(), DbError> {
        sqlx::query("DELETE FROM fundraiser_invoices WHERE id = ? AND fundraiser_id = ?")
            .bind(invoice_id)
            .bind(fundraiser_id)
            .execute(self.pool())
            .await
            .and_then(check_affected)
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn withdraw_from_fundraiser(
        &self,
        fundraiser_id: i64,
        author_id: i64,
        to_account_id: i64,
        amount: Money,
        title: &str,
    ) -> Result<DBFundraiserWithdrawal, DbError> {
        if amount <= 0 {
            return Err(DbError::Conflict);
        }

        let fundraiser = self.get_fundraiser(fundraiser_id).await?;
        if !fundraiser.is_active() || fundraiser.blocked {
            return Err(DbError::Conflict);
        }

        let collection = self.fundraiser_account(fundraiser_id).await?;
        let target = self.get_account(to_account_id).await?;
        if target.kind == account_kind::COLLECTION {
            return Err(DbError::Conflict);
        }

        let mut tx = self.pool().begin().await.map_err(DbError::from_sqlx)?;
        let transfer_id = transfer_in_tx(&mut tx, collection.id, target.id, amount, title).await?;

        let id = sqlx::query(
            "
                INSERT INTO fundraiser_withdrawals
                    (fundraiser_id, author_id, to_account_id, amount, title, transfer_id, created_at)
                VALUES (?, ?, ?, ?, ?, ?, ?)
            ",
        )
        .bind(fundraiser_id)
        .bind(author_id)
        .bind(to_account_id)
        .bind(amount)
        .bind(title)
        .bind(transfer_id)
        .bind(now())
        .execute(&mut *tx)
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        tx.commit().await.map_err(DbError::from_sqlx)?;

        sqlx::query_as::<_, DBFundraiserWithdrawal>(
            "SELECT * FROM fundraiser_withdrawals WHERE id = ?",
        )
        .bind(id)
        .fetch_one(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    pub async fn list_withdrawals(
        &self,
        fundraiser_id: i64,
    ) -> Result<Vec<DBFundraiserWithdrawal>, DbError> {
        sqlx::query_as::<_, DBFundraiserWithdrawal>(
            "
                SELECT * FROM fundraiser_withdrawals
                WHERE fundraiser_id = ?
                ORDER BY created_at DESC, id DESC
            ",
        )
        .bind(fundraiser_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    
    
    pub async fn deposit_to_fundraiser(
        &self,
        fundraiser_id: i64,
        author_id: i64,
        from_account_id: i64,
        amount: Money,
        title: &str,
    ) -> Result<DBFundraiserDeposit, DbError> {
        if amount <= 0 {
            return Err(DbError::Conflict);
        }
        let fundraiser = self.get_fundraiser(fundraiser_id).await?;
        if !fundraiser.is_active() {
            return Err(DbError::Conflict);
        }
        let collection = self.fundraiser_account(fundraiser_id).await?;

        let mut tx = self.pool().begin().await.map_err(DbError::from_sqlx)?;
        let transfer_id =
            transfer_in_tx(&mut tx, from_account_id, collection.id, amount, title).await?;

        let id = sqlx::query(
            "
                INSERT INTO fundraiser_deposits
                    (fundraiser_id, author_id, amount, title, transfer_id, created_at)
                VALUES (?, ?, ?, ?, ?, ?)
            ",
        )
        .bind(fundraiser_id)
        .bind(author_id)
        .bind(amount)
        .bind(title)
        .bind(transfer_id)
        .bind(now())
        .execute(&mut *tx)
        .await
        .map_err(DbError::from_sqlx)?
        .last_insert_rowid();

        tx.commit().await.map_err(DbError::from_sqlx)?;

        sqlx::query_as::<_, DBFundraiserDeposit>("SELECT * FROM fundraiser_deposits WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn list_deposits(
        &self,
        fundraiser_id: i64,
    ) -> Result<Vec<DBFundraiserDeposit>, DbError> {
        sqlx::query_as::<_, DBFundraiserDeposit>(
            "
                SELECT * FROM fundraiser_deposits
                WHERE fundraiser_id = ?
                ORDER BY created_at DESC, id DESC
            ",
        )
        .bind(fundraiser_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn close_fundraiser(&self, fundraiser_id: i64) -> Result<DBFundraiser, DbError> {
        let fundraiser = self.get_fundraiser(fundraiser_id).await?;
        if !fundraiser.is_active() {
            return Err(DbError::Conflict);
        }

        let collection = self.fundraiser_account(fundraiser_id).await?;
        let payments = sqlx::query_as::<_, DBFundraiserPayment>(
            "
                SELECT * FROM fundraiser_payments
                WHERE fundraiser_id = ? AND refunded = 0
                ORDER BY id
            ",
        )
        .bind(fundraiser_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)?;

        let total: Money = payments.iter().map(|payment| payment.amount).sum();
        let balance = collection.balance;

        let mut tx = self.pool().begin().await.map_err(DbError::from_sqlx)?;

        if balance > 0 {
            if total == 0 {
                
                let author_account = sqlx::query_as::<_, DBAccount>(
                    "SELECT * FROM accounts WHERE owner_id = ? AND kind = 'personal'",
                )
                .bind(fundraiser.author_id)
                .fetch_one(&mut *tx)
                .await
                .map_err(DbError::from_sqlx)?;

                transfer_in_tx(
                    &mut tx,
                    collection.id,
                    author_account.id,
                    balance,
                    &format!("Zwrot środków ze zbiórki: {}", fundraiser.title),
                )
                .await?;
            } else {
                let mut allocated: Money = 0;

                for (index, payment) in payments.iter().enumerate() {
                    let share = if index + 1 == payments.len() {
                        balance - allocated
                    } else {
                        balance * payment.amount / total
                    };
                    allocated += share;

                    if share <= 0 {
                        continue;
                    }

                    let payer_account = sqlx::query_as::<_, DBAccount>(
                        "SELECT * FROM accounts WHERE owner_id = ? AND kind = 'personal'",
                    )
                    .bind(payment.payer_id)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(DbError::from_sqlx)?;

                    transfer_in_tx(
                        &mut tx,
                        collection.id,
                        payer_account.id,
                        share,
                        &format!("Zwrot środków ze zbiórki: {}", fundraiser.title),
                    )
                    .await?;
                }
            }
        }

        sqlx::query("UPDATE fundraiser_payments SET refunded = 1 WHERE fundraiser_id = ?")
            .bind(fundraiser_id)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from_sqlx)?;

        sqlx::query("UPDATE fundraisers SET status = 'closed' WHERE id = ?")
            .bind(fundraiser_id)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from_sqlx)?;

        tx.commit().await.map_err(DbError::from_sqlx)?;
        self.get_fundraiser(fundraiser_id).await
    }
}

fn check_affected(result: sqlx::sqlite::SqliteQueryResult) -> Result<(), sqlx::Error> {
    if result.rows_affected() == 0 {
        Err(sqlx::Error::RowNotFound)
    } else {
        Ok(())
    }
}
