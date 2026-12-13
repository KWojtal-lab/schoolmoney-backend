pub mod chat;
pub mod classes;
pub mod finance;
pub mod fundraisers;
pub mod structs;
pub mod users;

use sqlx::error::ErrorKind;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Pool, Sqlite};
use std::error::Error;
use std::str::FromStr;


pub type Money = i64;


pub mod role {
    pub const PARENT: &str = "parent";
    pub const CHILD: &str = "child";
    pub const TREASURER: &str = "treasurer";
    pub const ADMIN: &str = "admin";
}


pub mod account_kind {
    pub const PERSONAL: &str = "personal";
    pub const COLLECTION: &str = "collection";
    pub const EXTERNAL: &str = "external";
}


pub mod class_status {
    pub const PENDING: &str = "pending";
    pub const ACTIVE: &str = "active";
}

#[derive(Debug, PartialEq, Eq)]
pub enum DbError {
    
    NotFound,
    
    NotUnique,
    
    InvalidRef,
    
    InsufficientFunds,
    
    Conflict,
    
    Connection,
}

impl DbError {
    
    
    fn from_sqlx(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => DbError::NotFound,
            sqlx::Error::Database(err) => match err.kind() {
                ErrorKind::UniqueViolation => DbError::NotUnique,
                ErrorKind::ForeignKeyViolation => DbError::InvalidRef,
                _ => DbError::Connection,
            },
            _ => DbError::Connection,
        }
    }
}

pub struct DatabaseConnection {
    pool: Pool<Sqlite>,
}

impl DatabaseConnection {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let options = SqliteConnectOptions::from_str("sqlite://schoolmoney-db.sqlite")?
            .create_if_missing(true)
            .foreign_keys(true);

        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?;

        sqlx::migrate!("../../migrations").run(&pool).await?;

        Ok(DatabaseConnection { pool })
    }

    pub(crate) fn pool(&self) -> &Pool<Sqlite> {
        &self.pool
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}
