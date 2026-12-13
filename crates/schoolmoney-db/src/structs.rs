use crate::Money;
use serde::Serialize;
use sqlx::FromRow;
use utoipa::ToSchema;



#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBUser {
    
    pub id: i64,
    
    pub first_name: String,
    
    pub last_name: String,
    
    pub email: Option<String>,
    
    #[serde(skip_serializing)]
    #[schema(ignore)]
    pub password_hash: String,
    
    #[serde(skip_serializing)]
    #[schema(ignore)]
    pub avatar: Option<Vec<u8>>,
    
    pub parent: Option<i64>,
    
    pub date_of_birth: i64,
    
    pub role: String,
    
    pub blocked: bool,
    
    pub class_id: Option<i64>,
    
    pub class_status: Option<String>,
}

impl DBUser {
    pub fn is_adult(&self) -> bool {
        self.role != crate::role::CHILD
    }

    pub fn is_admin(&self) -> bool {
        self.role == crate::role::ADMIN
    }

    pub fn is_treasurer(&self) -> bool {
        self.role == crate::role::TREASURER || self.role == crate::role::ADMIN
    }

    pub fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }
}

impl DBUser {
    
    pub fn verify_password(&self, password: &str) -> bool {
        use argon2::{Argon2, PasswordVerifier};
        Argon2::default()
            .verify_password(password.as_bytes(), self.password_hash.as_str())
            .is_ok()
    }
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBSchool {
    
    pub id: i64,
    
    pub name: String,
    
    pub city: Option<String>,
    
    pub address: Option<String>,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBClass {
    
    pub id: i64,
    
    pub name: String,
    
    pub school_id: i64,
    
    pub treasurer_id: i64,
    
    pub access_code: String,
    
    pub blocked: bool,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBClassInvite {
    
    pub id: i64,
    
    pub class_id: i64,
    
    pub created_by: i64,
    
    pub token: String,
    
    pub email: Option<String>,
    
    pub used_by: Option<i64>,
    
    pub expires_at: Option<i64>,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBAccount {
    
    pub id: i64,
    
    pub iban: String,
    
    pub owner_id: Option<i64>,
    
    pub kind: String,
    
    pub label: String,
    
    pub balance: Money,
    
    pub blocked: bool,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBTransfer {
    
    pub id: i64,
    
    pub from_account_id: Option<i64>,
    
    pub to_account_id: Option<i64>,
    
    pub amount: Money,
    
    pub title: String,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBFundraiser {
    
    pub id: i64,
    
    pub class_id: i64,
    
    pub author_id: i64,
    
    pub account_id: i64,
    
    pub title: String,
    
    pub goal: String,
    
    pub description: Option<String>,
    
    #[serde(skip_serializing)]
    #[schema(ignore)]
    pub logo: Option<Vec<u8>>,
    
    pub amount_per_child: Money,
    
    pub starts_at: i64,
    
    pub ends_at: i64,
    
    pub status: String,
    
    pub blocked: bool,
    
    pub created_at: i64,
}

impl DBFundraiser {
    pub fn is_active(&self) -> bool {
        self.status == "active"
    }
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBFundraiserPayment {
    
    pub id: i64,
    
    pub fundraiser_id: i64,
    
    pub child_id: i64,
    
    pub payer_id: i64,
    
    pub amount: Money,
    
    pub refunded: bool,
    
    pub transfer_id: Option<i64>,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBFundraiserInvoice {
    
    pub id: i64,
    
    pub fundraiser_id: i64,
    
    pub uploaded_by: i64,
    
    pub title: String,
    
    pub amount: Money,
    
    pub file_name: Option<String>,
    
    #[serde(skip_serializing)]
    #[schema(ignore)]
    pub file: Option<Vec<u8>>,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBFundraiserWithdrawal {
    
    pub id: i64,
    
    pub fundraiser_id: i64,
    
    pub author_id: i64,
    
    pub to_account_id: i64,
    
    pub amount: Money,
    
    pub title: String,
    
    pub transfer_id: Option<i64>,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBFundraiserDeposit {
    
    pub id: i64,
    
    pub fundraiser_id: i64,
    
    pub author_id: i64,
    
    pub amount: Money,
    
    pub title: String,
    
    pub transfer_id: Option<i64>,
    
    pub created_at: i64,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBWalletEntry {
    
    pub transfer_id: i64,
    
    pub direction: String,
    
    pub amount: Money,
    
    pub title: String,
    
    pub created_at: i64,
    
    pub counterparty_iban: Option<String>,
    
    pub counterparty_label: Option<String>,
    
    pub counterparty_kind: Option<String>,
    
    pub fundraiser_id: Option<i64>,
    
    pub fundraiser_title: Option<String>,
}


#[derive(Clone, Debug, FromRow, Serialize, ToSchema)]
pub struct DBChatMessage {
    
    pub id: i64,
    
    pub class_id: Option<i64>,
    
    pub sender_id: i64,
    
    pub recipient_id: Option<i64>,
    
    pub body: String,
    
    pub created_at: i64,
    
    pub read_at: Option<i64>,
}
