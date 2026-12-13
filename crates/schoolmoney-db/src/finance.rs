use crate::structs::{DBAccount, DBTransfer, DBWalletEntry};
use crate::{DatabaseConnection, DbError, Money, account_kind};


pub fn generate_iban() -> String {
    use rand::Rng;
    let mut rng = rand::rng();
    
    let bban: String = (0..24)
        .map(|_| char::from(b'0' + rng.random_range(0..10) as u8))
        .collect();

    
    let numeric = format!("{bban}252100");
    let check = 98 - (mod97(&numeric));
    format!("PL{check:02}{bban}")
}


pub fn is_valid_iban(iban: &str) -> bool {
    let iban = iban.replace(' ', "").to_ascii_uppercase();
    if iban.len() < 5 || !iban.is_ascii() {
        return false;
    }

    let (head, tail) = iban.split_at(4);
    let mut numeric = String::with_capacity(iban.len() * 2);
    for c in tail.chars().chain(head.chars()) {
        if c.is_ascii_digit() {
            numeric.push(c);
        } else if c.is_ascii_uppercase() {
            numeric.push_str(&(c as u32 - 'A' as u32 + 10).to_string());
        } else {
            return false;
        }
    }
    mod97(&numeric) == 1
}

fn mod97(digits: &str) -> u32 {
    let mut remainder = 0u32;
    for byte in digits.bytes() {
        remainder = (remainder * 10 + u32::from(byte - b'0')) % 97;
    }
    remainder
}

impl DatabaseConnection {
    
    pub async fn create_personal_account(&self, user_id: i64) -> Result<i64, DbError> {
        self.create_account(Some(user_id), account_kind::PERSONAL, "Konto główne")
            .await
    }

    
    pub async fn create_collection_account(&self, label: &str) -> Result<i64, DbError> {
        self.create_account(None, account_kind::COLLECTION, label)
            .await
    }

    
    pub async fn create_external_account(&self, label: &str) -> Result<i64, DbError> {
        self.create_account(None, account_kind::EXTERNAL, label)
            .await
    }

    async fn create_account(
        &self,
        owner_id: Option<i64>,
        kind: &str,
        label: &str,
    ) -> Result<i64, DbError> {
        
        
        for _ in 0..5 {
            let iban = generate_iban();
            let result = sqlx::query(
                "
                    INSERT INTO accounts (iban, owner_id, kind, label, created_at)
                    VALUES (?, ?, ?, ?, ?)
                ",
            )
            .bind(&iban)
            .bind(owner_id)
            .bind(kind)
            .bind(label)
            .bind(now())
            .execute(self.pool())
            .await;

            match result {
                Ok(result) => return Ok(result.last_insert_rowid()),
                Err(err) => {
                    let error = DbError::from_sqlx(err);
                    if error == DbError::NotUnique {
                        continue;
                    }
                    return Err(error);
                }
            }
        }
        Err(DbError::NotUnique)
    }

    pub async fn get_account(&self, id: i64) -> Result<DBAccount, DbError> {
        sqlx::query_as::<_, DBAccount>("SELECT * FROM accounts WHERE id = ?")
            .bind(id)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn get_account_by_iban(&self, iban: &str) -> Result<DBAccount, DbError> {
        let iban = iban.replace(' ', "").to_ascii_uppercase();
        sqlx::query_as::<_, DBAccount>("SELECT * FROM accounts WHERE iban = ?")
            .bind(iban)
            .fetch_one(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    pub async fn personal_account(&self, user_id: i64) -> Result<DBAccount, DbError> {
        sqlx::query_as::<_, DBAccount>(
            "SELECT * FROM accounts WHERE owner_id = ? AND kind = 'personal'",
        )
        .bind(user_id)
        .fetch_one(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn list_user_accounts(&self, user_id: i64) -> Result<Vec<DBAccount>, DbError> {
        sqlx::query_as::<_, DBAccount>(
            "
                SELECT * FROM accounts
                WHERE owner_id = ?
                   OR id IN (SELECT account_id FROM fundraisers WHERE author_id = ?)
                ORDER BY kind, id
            ",
        )
        .bind(user_id)
        .bind(user_id)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    pub async fn default_external_account(&self) -> Result<DBAccount, DbError> {
        sqlx::query_as::<_, DBAccount>(
            "SELECT * FROM accounts WHERE kind = 'external' ORDER BY id LIMIT 1",
        )
        .fetch_one(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    pub async fn list_external_accounts(&self) -> Result<Vec<DBAccount>, DbError> {
        sqlx::query_as::<_, DBAccount>("SELECT * FROM accounts WHERE kind = 'external' ORDER BY id")
            .fetch_all(self.pool())
            .await
            .map_err(DbError::from_sqlx)
    }

    
    pub async fn transfer(
        &self,
        from_account_id: i64,
        to_account_id: i64,
        amount: Money,
        title: &str,
    ) -> Result<i64, DbError> {
        let mut tx = self.pool().begin().await.map_err(DbError::from_sqlx)?;
        let transfer_id =
            transfer_in_tx(&mut tx, from_account_id, to_account_id, amount, title).await?;
        tx.commit().await.map_err(DbError::from_sqlx)?;
        Ok(transfer_id)
    }

    
    pub async fn list_transfers(
        &self,
        account_id: i64,
        limit: i64,
    ) -> Result<Vec<DBTransfer>, DbError> {
        sqlx::query_as::<_, DBTransfer>(
            "
                SELECT * FROM transfers
                WHERE from_account_id = ? OR to_account_id = ?
                ORDER BY created_at DESC, id DESC
                LIMIT ?
            ",
        )
        .bind(account_id)
        .bind(account_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }

    
    
    pub async fn wallet_history(
        &self,
        account_id: i64,
        limit: i64,
    ) -> Result<Vec<DBWalletEntry>, DbError> {
        sqlx::query_as::<_, DBWalletEntry>(
            "
                SELECT t.id AS transfer_id,
                       CASE WHEN t.from_account_id = ? THEN 'out' ELSE 'in' END AS direction,
                       t.amount,
                       t.title,
                       t.created_at,
                       other.iban AS counterparty_iban,
                       other.label AS counterparty_label,
                       other.kind AS counterparty_kind,
                       f.id AS fundraiser_id,
                       f.title AS fundraiser_title
                FROM transfers t
                LEFT JOIN accounts other
                       ON other.id = CASE
                           WHEN t.from_account_id = ? THEN t.to_account_id
                           ELSE t.from_account_id
                       END
                LEFT JOIN fundraisers f ON f.account_id = other.id
                WHERE t.from_account_id = ? OR t.to_account_id = ?
                ORDER BY t.created_at DESC, t.id DESC
                LIMIT ?
            ",
        )
        .bind(account_id)
        .bind(account_id)
        .bind(account_id)
        .bind(account_id)
        .bind(limit)
        .fetch_all(self.pool())
        .await
        .map_err(DbError::from_sqlx)
    }
}




pub(crate) async fn transfer_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    from_account_id: i64,
    to_account_id: i64,
    amount: Money,
    title: &str,
) -> Result<i64, DbError> {
    if amount <= 0 {
        return Err(DbError::Conflict);
    }

    let from = sqlx::query_as::<_, DBAccount>("SELECT * FROM accounts WHERE id = ?")
        .bind(from_account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(DbError::from_sqlx)?;
    let to = sqlx::query_as::<_, DBAccount>("SELECT * FROM accounts WHERE id = ?")
        .bind(to_account_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(DbError::from_sqlx)?;

    if from.blocked || to.blocked {
        return Err(DbError::Conflict);
    }
    if from.kind != account_kind::EXTERNAL && from.balance < amount {
        return Err(DbError::InsufficientFunds);
    }

    sqlx::query("UPDATE accounts SET balance = balance - ? WHERE id = ?")
        .bind(amount)
        .bind(from.id)
        .execute(&mut **tx)
        .await
        .map_err(DbError::from_sqlx)?;
    sqlx::query("UPDATE accounts SET balance = balance + ? WHERE id = ?")
        .bind(amount)
        .bind(to.id)
        .execute(&mut **tx)
        .await
        .map_err(DbError::from_sqlx)?;

    sqlx::query(
        "
            INSERT INTO transfers (from_account_id, to_account_id, amount, title, created_at)
            VALUES (?, ?, ?, ?, ?)
        ",
    )
    .bind(from.id)
    .bind(to.id)
    .bind(amount)
    .bind(title)
    .bind(now())
    .execute(&mut **tx)
    .await
    .map(|result| result.last_insert_rowid())
    .map_err(DbError::from_sqlx)
}


pub fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

#[cfg(test)]
mod tests {
    use super::{generate_iban, is_valid_iban};

    #[test]
    fn generated_iban_is_valid() {
        for _ in 0..50 {
            let iban = generate_iban();
            assert_eq!(iban.len(), 28);
            assert!(is_valid_iban(&iban), "niepoprawny IBAN: {iban}");
        }
    }
}
